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

    private const int MAX_FAILED_ATTEMPTS_PER_SOURCE = 20;

    private const int DECAY_SECONDS = 60;

    private static ?string $timingHash = null;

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
            'username' => ['required', 'string', 'max:512'],
            'password' => ['required', 'string', 'max:1024'],
            'remote_ip' => ['nullable', 'ip'],
        ]);

        $nodeId = (int) $credential->node_id;
        $username = (string) $request->input('username');
        $password = (string) $request->input('password');
        $sourceIp = (string) ($request->input('remote_ip') ?: $request->ip());

        $sourceThrottleKey = $this->sourceThrottleKey($nodeId, $sourceIp);

        if (RateLimiter::tooManyAttempts($sourceThrottleKey, self::MAX_FAILED_ATTEMPTS_PER_SOURCE)) {
            return $this->tooManyAttemptsResponse($sourceThrottleKey);
        }

        $parsed = $this->parseUsername($username);

        if ($parsed === null) {
            RateLimiter::hit($sourceThrottleKey, self::DECAY_SECONDS);
            $this->burnPasswordCheck($password);

            return $this->deniedResponse();
        }

        [$email, $serverId] = $parsed;

        $emailThrottleKey = $this->emailThrottleKey($email);
        $nodeUsernameThrottleKey = $this->nodeUsernameThrottleKey($nodeId, $email, $serverId);

        foreach ([$emailThrottleKey, $nodeUsernameThrottleKey] as $throttleKey) {
            if (RateLimiter::tooManyAttempts($throttleKey, self::MAX_FAILED_ATTEMPTS)) {
                return $this->tooManyAttemptsResponse($throttleKey);
            }
        }

        $user = User::query()->where('email', $email)->first();

        if ($user && Str::lower($user->email) !== $email) {
            $user = null;
        }

        $userThrottleKey = $user ? $this->userThrottleKey($user->id) : null;

        if ($userThrottleKey !== null && RateLimiter::tooManyAttempts($userThrottleKey, self::MAX_FAILED_ATTEMPTS)) {
            return $this->tooManyAttemptsResponse($userThrottleKey);
        }

        RateLimiter::hit($sourceThrottleKey, self::DECAY_SECONDS);
        RateLimiter::hit($emailThrottleKey, self::DECAY_SECONDS);
        RateLimiter::hit($nodeUsernameThrottleKey, self::DECAY_SECONDS);

        if ($userThrottleKey !== null) {
            RateLimiter::hit($userThrottleKey, self::DECAY_SECONDS);
        }

        $server = Server::query()
            ->where('id', $serverId)
            ->where('node_id', $nodeId)
            ->first();

        $serverUser = $server && $user
            ? ServerUser::query()
                ->where('server_id', $server->id)
                ->where('user_id', $user->id)
                ->first()
            : null;

        $hasAccess = $server !== null
            && $user !== null
            && ! $user->isSuspended()
            && (
                $user->is_admin
                || $server->user_id === $user->id
                || ($serverUser?->hasPermission(ServerUser::PERMISSION_FILE_SFTP) ?? false)
            );

        if (! $hasAccess) {
            $this->burnPasswordCheck($password);

            return $this->deniedResponse();
        }

        if (! Hash::check($password, $user->password)) {
            return $this->deniedResponse();
        }

        RateLimiter::clear($emailThrottleKey);
        RateLimiter::clear($nodeUsernameThrottleKey);
        RateLimiter::clear($userThrottleKey);
        RateLimiter::decrement($sourceThrottleKey, self::DECAY_SECONDS);

        return response()->json([
            'server_id' => $server->id,
            'user_id' => $user->id,
            'permissions' => $this->resolvePermissions($user, $server, $serverUser),
        ]);
    }

    /**
     * Parse the "email.server_id" SFTP username.
     *
     * @return array{0: string, 1: int}|null
     */
    private function parseUsername(string $username): ?array
    {
        $lastDot = strrpos($username, '.');

        if ($lastDot === false) {
            return null;
        }

        $email = Str::lower(trim(substr($username, 0, $lastDot)));
        $serverIdStr = substr($username, $lastDot + 1);

        if ($email === '' || ! ctype_digit($serverIdStr)) {
            return null;
        }

        return [$email, (int) $serverIdStr];
    }

    /**
     * Every authentication failure returns the same body so callers cannot distinguish
     * unknown accounts, foreign servers, missing permissions, suspensions, or bad passwords.
     */
    private function deniedResponse(): JsonResponse
    {
        return response()->json(
            ['message' => 'Invalid credentials.'],
            Response::HTTP_FORBIDDEN,
        );
    }

    /**
     * Run a password hash comparison on early failures so response timing does not reveal
     * whether the account has access to the requested server.
     */
    private function burnPasswordCheck(string $password): void
    {
        self::$timingHash ??= Hash::make(Str::random(40));

        Hash::check($password, self::$timingHash);
    }

    private function sourceThrottleKey(int $nodeId, string $sourceIp): string
    {
        return "sftp-auth|node:{$nodeId}|ip:{$sourceIp}";
    }

    private function nodeUsernameThrottleKey(int $nodeId, string $email, int $serverId): string
    {
        return "sftp-auth|node:{$nodeId}|username:".trim(Str::transliterate($email)).".{$serverId}";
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

        return array_values(array_filter(
            $serverUser?->expandedPermissions() ?? [],
            fn (string $permission): bool => str_starts_with($permission, 'file.'),
        ));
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
