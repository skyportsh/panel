<?php

namespace App\Providers;

use App\Contracts\DatabaseProvisioner;
use App\Hashing\CompatibleArgon2IdHasher;
use App\Models\ApiKey;
use App\Models\NodeCredential;
use App\Services\Database\PdoDatabaseProvisioner;
use App\Support\AuditContext;
use Carbon\CarbonImmutable;
use Illuminate\Cache\RateLimiting\Limit;
use Illuminate\Http\Middleware\TrustProxies;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Date;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Hash;
use Illuminate\Support\Facades\RateLimiter;
use Illuminate\Support\ServiceProvider;
use Illuminate\Validation\Rules\Password;

class AppServiceProvider extends ServiceProvider
{
    /**
     * Bootstrap any application services.
     */
    public function boot(): void
    {
        $this->app->scoped(AuditContext::class);
        $this->app->bind(DatabaseProvisioner::class, PdoDatabaseProvisioner::class);

        $trustedProxies = config('api.trusted_proxies', []);
        TrustProxies::at(is_array($trustedProxies) || is_string($trustedProxies) ? $trustedProxies : []);

        Hash::extend('argon2id', function ($app): CompatibleArgon2IdHasher {
            return new CompatibleArgon2IdHasher(
                $app['config']->get('hashing.argon') ?? [],
            );
        });

        $this->configureDefaults();
    }

    /**
     * Configure default behaviors for production-ready applications.
     */
    protected function configureDefaults(): void
    {
        Date::use(CarbonImmutable::class);

        DB::prohibitDestructiveCommands(app()->isProduction());

        RateLimiter::for('daemon', function (Request $request): Limit {
            $bearerToken = $request->bearerToken();
            $nodeId = is_string($bearerToken) && $bearerToken !== ''
                ? NodeCredential::query()
                    ->where('daemon_secret_hash', hash('sha256', $bearerToken))
                    ->value('node_id')
                : null;

            if ($nodeId !== null) {
                return Limit::perMinute(300)->by('daemon-node:'.$nodeId);
            }

            return Limit::perMinute(60)->by('daemon-ip:'.$request->ip());
        });

        $this->configureClientRateLimiters();

        RateLimiter::for('api-v1', function (Request $request): Limit {
            $apiKey = $request->attributes->get('api_key');

            if ($apiKey instanceof ApiKey) {
                $defaultLimit = $apiKey->type === ApiKey::TYPE_APPLICATION
                    ? (int) config('api.rate_limits.application', 300)
                    : (int) config('api.rate_limits.client', 120);
                $maxCustom = (int) config('api.rate_limits.max_custom', 2000);
                $perMinute = $apiKey->rate_limit !== null
                    ? max(1, min($apiKey->rate_limit, $maxCustom))
                    : max(1, $defaultLimit);

                return Limit::perMinute($perMinute)->by("api-key:{$apiKey->id}");
            }

            return Limit::perMinute(
                max(1, (int) config('api.rate_limits.unauthenticated', 30)),
            )->by('api-ip:'.$request->ip());
        });

        RateLimiter::for('api-docs', function (Request $request): Limit {
            return Limit::perMinute(
                max(1, (int) config('api.rate_limits.docs', 120)),
            )->by('api-docs:'.$request->ip());
        });

        Password::defaults(
            function (): Password {
                $rule = Password::min(12)
                    ->mixedCase()
                    ->letters()
                    ->numbers()
                    ->symbols();

                return app()->isProduction()
                    ? $rule->uncompromised()
                    : $rule;
            },
        );
    }

    /**
     * Per-user rate limiters for web client (session) mutation routes. Read requests are never
     * throttled by the general limiter so page loads and polling remain unaffected.
     */
    protected function configureClientRateLimiters(): void
    {
        $perUser = static fn (Request $request, string $scope): string => $scope.':'.($request->user()?->getAuthIdentifier() ?? 'ip:'.$request->ip());

        RateLimiter::for('client-mutations', function (Request $request) use ($perUser): Limit {
            if ($request->isMethodSafe()) {
                return Limit::none();
            }

            return Limit::perMinute(120)->by($perUser($request, 'client-mutations'));
        });

        RateLimiter::for('client-power', fn (Request $request): Limit => Limit::perMinute(30)->by($perUser($request, 'client-power')));

        RateLimiter::for('client-allocations', fn (Request $request): Limit => Limit::perMinute(20)->by($perUser($request, 'client-allocations')));

        RateLimiter::for('client-databases', fn (Request $request): Limit => Limit::perMinute(10)->by($perUser($request, 'client-databases')));

        RateLimiter::for('client-uploads', fn (Request $request): Limit => Limit::perMinute(60)->by($perUser($request, 'client-uploads')));

        RateLimiter::for('client-archives', fn (Request $request): Limit => Limit::perMinute(10)->by($perUser($request, 'client-archives')));
    }
}
