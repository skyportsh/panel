<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Concerns\PasswordValidationRules;
use App\Concerns\ProfileValidationRules;
use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Resources\Api\V1\ActivityResource;
use App\Http\Resources\Api\V1\ApiKeyResource;
use App\Http\Resources\Api\V1\UserResource;
use App\Models\User;
use App\Models\UserActivity;
use App\Services\Api\ApiKeyService;
use Illuminate\Auth\SessionGuard;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Hash;
use Illuminate\Support\Facades\Schema;
use Illuminate\Support\Str;
use Illuminate\Validation\ValidationException;
use Symfony\Component\HttpFoundation\Response;

class AccountController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;
    use PasswordValidationRules;
    use ProfileValidationRules;

    public function __construct(
        private ApiKeyService $apiKeyService,
    ) {}

    public function show(Request $request): JsonResponse
    {
        /** @var User $user */
        $user = $request->user();
        $apiKey = $this->apiKey($request);

        return $this->resourceResponse('account', [
            ...UserResource::transform($user),
            'api_key' => ApiKeyResource::transform($apiKey),
        ]);
    }

    public function update(Request $request): JsonResponse
    {
        /** @var User $user */
        $user = $request->user();

        if ($request->has('email') && is_string($request->input('email'))) {
            $request->merge(['email' => mb_strtolower(trim($request->input('email')))]);
        }

        $validated = $request->validate($this->profileRules($user->id));
        $emailChanged = mb_strtolower($validated['email']) !== mb_strtolower((string) $user->email);

        if ($emailChanged) {
            $currentPassword = $request->input('current_password');
            $authoritativeHash = (string) User::query()->whereKey($user->id)->value('password');

            if (! is_string($currentPassword) || $currentPassword === '') {
                throw ValidationException::withMessages([
                    'current_password' => 'Your current password is required to change your email address.',
                ]);
            }

            if ($authoritativeHash === '' || ! Hash::check($currentPassword, $authoritativeHash)) {
                throw ValidationException::withMessages([
                    'current_password' => 'The provided password does not match your current password.',
                ]);
            }
        }

        $user->fill([
            'name' => $validated['name'],
            'email' => $validated['email'],
        ]);

        if ($emailChanged) {
            $user->email_verified_at = null;
            $user->setRememberToken(Str::random(60));
        }

        $user->save();

        if ($emailChanged) {
            $connection = config('session.connection');
            $table = (string) config('session.table', 'sessions');

            if (config('session.driver') === 'database' && Schema::connection($connection)->hasTable($table)) {
                DB::connection($connection)->table($table)->where('user_id', $user->id)->delete();
            }
        }

        $this->apiKeyService->flushCacheForUser($user);

        return $this->resourceResponse('user', UserResource::transform($user));
    }

    public function updatePassword(Request $request): JsonResponse
    {
        /** @var User $user */
        $user = $request->user();

        $validated = $request->validate([
            'current_password' => ['required', 'string'],
            'password' => $this->passwordRules(),
        ]);

        $authoritativeHash = (string) User::query()->whereKey($user->id)->value('password');

        if ($authoritativeHash === '' || ! Hash::check((string) $validated['current_password'], $authoritativeHash)) {
            throw ValidationException::withMessages([
                'current_password' => 'The provided password does not match your current password.',
            ]);
        }

        $user->update([
            'password' => $validated['password'],
        ]);

        $user->setRememberToken(Str::random(60));
        $user->save();

        $connection = config('session.connection');
        $table = (string) config('session.table', 'sessions');

        if (config('session.driver') === 'database' && Schema::connection($connection)->hasTable($table)) {
            DB::connection($connection)->table($table)->where('user_id', $user->id)->delete();
        }

        return $this->resourceResponse('account_password', [
            'updated' => true,
        ]);
    }

    public function activity(Request $request): JsonResponse
    {
        /** @var User $user */
        $user = $request->user();

        $query = $user->activities()->orderByDesc('id');

        if ($request->filled('method')) {
            $query->where('method', strtoupper($request->string('method')->value()));
        }

        if ($request->filled('search')) {
            $search = $request->string('search')->value();
            $query->where(function ($sub) use ($search): void {
                $sub->where('action', 'like', "%{$search}%")
                    ->orWhere('path', 'like', "%{$search}%");
            });
        }

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'activity',
            fn (UserActivity $activity): array => ActivityResource::transform($activity, true),
        );
    }

    public function sessions(Request $request): JsonResponse
    {
        /** @var User $user */
        $user = $request->user();

        if (config('session.driver') !== 'database') {
            return $this->collectionResponse(
                collect(),
                'session',
                fn (array $session): array => $session,
                ['session_driver' => config('session.driver'), 'managed' => false],
            );
        }

        $connection = config('session.connection');
        $table = (string) config('session.table', 'sessions');

        if (! Schema::connection($connection)->hasTable($table)) {
            return $this->collectionResponse(collect(), 'session', fn (array $s): array => $s);
        }

        $activeThreshold = now()
            ->subMinutes((int) config('session.lifetime', 120))
            ->timestamp;

        $sessions = DB::connection($connection)
            ->table($table)
            ->where('user_id', $user->id)
            ->where('last_activity', '>=', $activeThreshold)
            ->orderByDesc('last_activity')
            ->get()
            ->map(fn (object $session): array => [
                'id' => (string) $session->id,
                'ip_address' => $session->ip_address,
                'user_agent' => $session->user_agent,
                'last_activity_at' => Carbon::createFromTimestamp((int) $session->last_activity)->toIso8601String(),
            ]);

        return $this->collectionResponse(
            $sessions,
            'session',
            fn (array $session): array => $session,
            ['session_driver' => 'database', 'managed' => true],
        );
    }

    public function destroySession(Request $request, string $session): JsonResponse
    {
        /** @var User $user */
        $user = $request->user();

        if (config('session.driver') !== 'database') {
            return $this->errorResponse(
                'SessionDriverUnsupported',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                'Session revocation is only available when the database session driver is enabled.',
            );
        }

        $connection = config('session.connection');
        $table = (string) config('session.table', 'sessions');

        $deleted = DB::connection($connection)
            ->table($table)
            ->where('id', $session)
            ->where('user_id', $user->id)
            ->delete();

        if ($deleted === 0) {
            return $this->errorResponse('NotFoundHttpException', Response::HTTP_NOT_FOUND, 'Session not found.');
        }

        $guard = Auth::guard('web');
        if ($guard instanceof SessionGuard) {
            $guard->getProvider()->updateRememberToken($user, Str::random(60));
        }

        return $this->emptyResponse();
    }
}
