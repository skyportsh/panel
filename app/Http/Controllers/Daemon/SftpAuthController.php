<?php

namespace App\Http\Controllers\Daemon;

use App\Http\Controllers\Controller;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use Illuminate\Contracts\Encryption\DecryptException;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Hash;
use Illuminate\Support\Facades\RateLimiter;
use Illuminate\Support\Str;
use Symfony\Component\HttpFoundation\Response;

class SftpAuthController extends Controller
{
    private const int MAX_FAILED_ATTEMPTS = 5;

    private const int DECAY_SECONDS = 60;

    public function store(Request $request): JsonResponse
    {
        $daemonSecret = $request->bearerToken();

        if (! $daemonSecret) {
            return response()->json(
                ['message' => 'Missing daemon secret.'],
                Response::HTTP_UNAUTHORIZED,
            );
        }

        $credential = $this->resolveNodeCredential($daemonSecret);

        if (! $credential) {
            return response()->json(
                ['message' => 'Invalid daemon secret.'],
                Response::HTTP_UNAUTHORIZED,
            );
        }

        $request->validate([
            'username' => ['required', 'string'],
            'password' => ['required', 'string'],
        ]);

        $username = $request->input('username');
        $password = $request->input('password');

        // Username format: "email.server_id"
        $lastDot = strrpos($username, '.');

        if ($lastDot === false) {
            return response()->json(
                ['message' => 'Invalid username format. Use email.server_id.'],
                Response::HTTP_FORBIDDEN,
            );
        }

        $email = Str::lower(trim(substr($username, 0, $lastDot)));
        $serverIdStr = substr($username, $lastDot + 1);

        if ($email === '' || ! is_numeric($serverIdStr)) {
            return response()->json(
                ['message' => 'Invalid username format. Use email.server_id.'],
                Response::HTTP_FORBIDDEN,
            );
        }

        $serverId = (int) $serverIdStr;
        $emailThrottleKey = $this->emailThrottleKey($email);

        if (RateLimiter::tooManyAttempts($emailThrottleKey, self::MAX_FAILED_ATTEMPTS)) {
            return $this->tooManyAttemptsResponse($emailThrottleKey);
        }

        $user = User::query()->where('email', $email)->first();

        if ($user && Str::lower($user->email) !== $email) {
            $user = null;
        }

        $userThrottleKey = $user ? $this->userThrottleKey($user->id) : null;

        if ($userThrottleKey !== null && RateLimiter::tooManyAttempts($userThrottleKey, self::MAX_FAILED_ATTEMPTS)) {
            return $this->tooManyAttemptsResponse($userThrottleKey);
        }

        RateLimiter::hit($emailThrottleKey, self::DECAY_SECONDS);

        if ($userThrottleKey !== null) {
            RateLimiter::hit($userThrottleKey, self::DECAY_SECONDS);
        }

        if (! $user || ! Hash::check($password, $user->password)) {
            return response()->json(
                ['message' => 'Invalid credentials.'],
                Response::HTTP_FORBIDDEN,
            );
        }

        if ($user->isSuspended()) {
            return response()->json(
                ['message' => 'This account is suspended.'],
                Response::HTTP_FORBIDDEN,
            );
        }

        $server = Server::query()
            ->where('id', $serverId)
            ->where('node_id', $credential->node_id)
            ->first();

        if (! $server) {
            return response()->json(
                ['message' => 'Server not found on this node.'],
                Response::HTTP_FORBIDDEN,
            );
        }

        $serverUser = ServerUser::query()
            ->where('server_id', $server->id)
            ->where('user_id', $user->id)
            ->first();

        $hasAccess = $user->is_admin
            || $server->user_id === $user->id
            || ($serverUser && $serverUser->hasPermission(ServerUser::PERMISSION_FILE_SFTP));

        if (! $hasAccess) {
            return response()->json(
                ['message' => 'You do not have file access permissions for this server.'],
                Response::HTTP_FORBIDDEN,
            );
        }

        RateLimiter::clear($emailThrottleKey);
        RateLimiter::clear($userThrottleKey);

        return response()->json([
            'server_id' => $server->id,
            'user_id' => $user->id,
            'permissions' => $this->resolvePermissions($user, $server, $serverUser),
        ]);
    }

    private function emailThrottleKey(string $email): string
    {
        return 'sftp-auth|email:'.trim(Str::transliterate(Str::lower(trim($email))));
    }

    private function userThrottleKey(int $userId): string
    {
        return "sftp-auth|user:{$userId}";
    }

    private function tooManyAttemptsResponse(string $throttleKey): JsonResponse
    {
        $retryAfter = max(1, RateLimiter::availableIn($throttleKey));

        return response()->json(
            ['message' => 'Too many authentication attempts. Please try again later.'],
            Response::HTTP_TOO_MANY_REQUESTS,
            ['Retry-After' => (string) $retryAfter],
        );
    }

    /**
     * @return list<string>
     */
    private function resolvePermissions(User $user, Server $server, ?ServerUser $serverUser): array
    {
        if ($user->is_admin || $server->user_id === $user->id) {
            return ['*'];
        }

        return $serverUser?->permissionList() ?? [];
    }

    private function resolveNodeCredential(string $bearerToken): ?NodeCredential
    {
        $credential = NodeCredential::query()
            ->where('daemon_secret_hash', hash('sha256', $bearerToken))
            ->first();

        if ($credential) {
            return $credential;
        }

        // Legacy skyportd releases (<= 1.0.0-alpha9) send daemon_callback_token on SFTP auth requests.
        return NodeCredential::query()
            ->whereNotNull('daemon_callback_token')
            ->get(['id', 'node_id', 'daemon_callback_token'])
            ->first(function (NodeCredential $candidate) use ($bearerToken): bool {
                try {
                    $callbackToken = $candidate->daemon_callback_token;
                } catch (DecryptException) {
                    return false;
                }

                return is_string($callbackToken)
                    && $callbackToken !== ''
                    && hash_equals($callbackToken, $bearerToken);
            });
    }
}
