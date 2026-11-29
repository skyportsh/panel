<?php

use App\Actions\Fortify\CreateNewUser;
use App\Services\Api\ApiKeyAuthenticationService;
use App\Services\Api\ApiKeyService;
use App\Services\Api\ApiPermissionRegistry;
use App\Services\Api\OpenApiSpecificationService;
use App\Services\DatabaseHostService;
use App\Services\NodeAllocationService;
use App\Services\ServerAllocationService;
use App\Services\ServerBackupService;
use App\Services\ServerDatabaseService;
use App\Services\ServerInterconnectService;
use App\Services\ServerManagementService;
use App\Services\ServerSubuserService;
use App\Support\WebAuthn\PasskeyService;
use Illuminate\Contracts\Config\Repository as ConfigRepository;
use Illuminate\Contracts\Container\Container;
use Illuminate\Contracts\Session\Session;
use Illuminate\Http\Request;

test(
    'octane sensitive services do not capture request scoped dependencies in constructors',
    function () {
        collect([
            CreateNewUser::class,
            PasskeyService::class,
            ApiKeyAuthenticationService::class,
            ApiKeyService::class,
            ApiPermissionRegistry::class,
            OpenApiSpecificationService::class,
            ServerManagementService::class,
            ServerBackupService::class,
            ServerDatabaseService::class,
            ServerAllocationService::class,
            ServerSubuserService::class,
            ServerInterconnectService::class,
            NodeAllocationService::class,
            DatabaseHostService::class,
        ])->each(function (
            string $class,
        ): void {
            $constructor = new ReflectionClass($class)->getConstructor();

            if ($constructor === null) {
                expect(true)->toBeTrue();

                return;
            }

            $parameterTypes = collect($constructor->getParameters())
                ->map(
                    fn (ReflectionParameter $parameter): ?string => $parameter
                        ->getType()
                        ?->getName(),
                )
                ->filter()
                ->values()
                ->all();

            expect($parameterTypes)
                ->not->toContain(Request::class)
                ->not->toContain(Session::class)
                ->not->toContain(Container::class)
                ->not->toContain(ConfigRepository::class);
        });
    },
);
