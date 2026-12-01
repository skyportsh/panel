<?php

namespace App\Http\Requests\ApiKeys;

use App\Models\ApiKey;
use App\Models\Server;
use App\Rules\ValidIpOrCidr;
use App\Services\Api\ApiPermissionRegistry;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;
use Illuminate\Validation\Validator;

class StoreApiKeyRequest extends FormRequest
{
    public function authorize(): bool
    {
        $user = $this->user();

        if ($user === null) {
            return false;
        }

        /** @var ApiKey|null $currentKey */
        $currentKey = $this->attributes->get('api_key');

        if ($this->routeIs('admin.api-keys.*')) {
            return $user->is_admin;
        }

        if ($this->routeIs('api.v1.application.api-keys.*') || $currentKey?->type === ApiKey::TYPE_APPLICATION) {
            return $user->is_admin
                && $currentKey instanceof ApiKey
                && $currentKey->type === ApiKey::TYPE_APPLICATION
                && $currentKey->hasPermission('admin.api_keys.create');
        }

        if ($currentKey instanceof ApiKey) {
            return $currentKey->type === ApiKey::TYPE_CLIENT
                && $currentKey->hasPermission('account.api_keys.create');
        }

        return true;
    }

    protected function prepareForValidation(): void
    {
        if (is_string($this->input('allowed_ips'))) {
            $ips = array_values(array_filter(
                array_map('trim', preg_split('/[\s,]+/', $this->input('allowed_ips')) ?: []),
                static fn (string $ip): bool => $ip !== '',
            ));
            $this->merge(['allowed_ips' => $ips === [] ? null : $ips]);
        }

        if ($this->input('expires_at') === '') {
            $this->merge(['expires_at' => null]);
        }

        if ($this->input('rate_limit') === '') {
            $this->merge(['rate_limit' => null]);
        }
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        $type = $this->resolvedType();
        $registry = app(ApiPermissionRegistry::class);
        $maxIps = (int) config('api.limits.max_allowed_ips', 50);
        $maxServers = (int) config('api.limits.max_allowed_servers', 250);
        $maxRateLimit = (int) config('api.rate_limits.max_custom', 2000);

        return [
            'name' => ['required', 'string', 'min:1', 'max:120'],
            'permissions' => ['required', 'array', 'min:1'],
            'permissions.*' => [
                'required',
                'string',
                Rule::in($registry->allowedInputPermissionsForType($type)),
            ],
            'allowed_ips' => ['nullable', 'array', 'min:1', "max:{$maxIps}"],
            'allowed_ips.*' => ['required', 'string', new ValidIpOrCidr],
            'allowed_servers' => ['nullable', 'array', 'min:1', "max:{$maxServers}"],
            'allowed_servers.*' => ['required', 'integer', 'exists:servers,id'],
            'rate_limit' => ['nullable', 'integer', 'min:1', "max:{$maxRateLimit}"],
            'expires_at' => ['nullable', 'date', 'after:now'],
        ];
    }

    public function after(): array
    {
        return [
            function (Validator $validator): void {
                $user = $this->user();
                $type = $this->resolvedType();

                if ($user === null) {
                    return;
                }

                if ($type === ApiKey::TYPE_CLIENT && is_array($this->input('allowed_servers')) && ! $user->is_admin) {
                    $serverIds = array_map('intval', $this->input('allowed_servers'));
                    $accessibleCount = Server::query()
                        ->whereIn('id', $serverIds)
                        ->where(function ($query) use ($user): void {
                            $query->where('user_id', $user->id)
                                ->orWhereHas('serverUsers', fn ($sub) => $sub->where('user_id', $user->id));
                        })
                        ->count();

                    if ($accessibleCount !== count(array_unique($serverIds))) {
                        $validator->errors()->add(
                            'allowed_servers',
                            'You can only scope an API key to servers you have access to.',
                        );
                    }
                }
            },
        ];
    }

    protected function resolvedType(): string
    {
        if ($this->routeIs('admin.api-keys.*') || $this->routeIs('api.v1.application.api-keys.*')) {
            return ApiKey::TYPE_APPLICATION;
        }

        return ApiKey::TYPE_CLIENT;
    }
}
