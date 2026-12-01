<?php

namespace App\Http\Requests\ApiKeys;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiKeyDelegation;
use App\Models\ApiKey;
use App\Models\Server;
use App\Rules\ValidIpOrCidr;
use App\Services\Api\ApiPermissionRegistry;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;
use Illuminate\Validation\Validator;
use Symfony\Component\HttpFoundation\Response;

class UpdateApiKeyRequest extends FormRequest
{
    use AuthorizesApiKeyDelegation;

    public function authorize(): bool
    {
        $user = $this->user();
        $apiKey = $this->route('apiKey');

        if ($user === null || ! $apiKey instanceof ApiKey) {
            return false;
        }

        /** @var ApiKey|null $currentKey */
        $currentKey = $this->attributes->get('api_key');

        if ($this->routeIs('admin.api-keys.*')) {
            return $user->is_admin;
        }

        if ($this->routeIs('api.v1.application.api-keys.*') || $currentKey?->type === ApiKey::TYPE_APPLICATION) {
            if (! $user->is_admin || ! $currentKey instanceof ApiKey || $currentKey->type !== ApiKey::TYPE_APPLICATION) {
                return false;
            }

            if (! $currentKey->hasPermission('admin.api_keys.update')) {
                return false;
            }

            $this->ensureTargetKeyWithinDelegationEnvelope($currentKey, $apiKey, ApiKey::TYPE_APPLICATION);

            return true;
        }

        if ($currentKey instanceof ApiKey) {
            if ($currentKey->type !== ApiKey::TYPE_CLIENT || ! $currentKey->hasPermission('account.api_keys.update')) {
                return false;
            }
        }

        abort_unless(
            $apiKey->user_id === $user->id && $apiKey->type === ApiKey::TYPE_CLIENT,
            Response::HTTP_NOT_FOUND,
            'API key not found.',
        );

        if ($currentKey instanceof ApiKey) {
            $this->ensureTargetKeyWithinDelegationEnvelope($currentKey, $apiKey, ApiKey::TYPE_CLIENT);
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
        /** @var ApiKey|null $apiKey */
        $apiKey = $this->route('apiKey');
        $type = $apiKey?->type ?? ApiKey::TYPE_CLIENT;
        $registry = app(ApiPermissionRegistry::class);
        $maxIps = (int) config('api.limits.max_allowed_ips', 50);
        $maxServers = (int) config('api.limits.max_allowed_servers', 250);
        $maxRateLimit = (int) config('api.rate_limits.max_custom', 2000);

        return [
            'name' => ['sometimes', 'required', 'string', 'min:1', 'max:120'],
            'permissions' => ['sometimes', 'required', 'array', 'min:1'],
            'permissions.*' => [
                'required',
                'string',
                Rule::in($registry->allowedInputPermissionsForType($type)),
            ],
            'allowed_ips' => ['sometimes', 'nullable', 'array', 'min:1', "max:{$maxIps}"],
            'allowed_ips.*' => ['required', 'string', new ValidIpOrCidr],
            'allowed_servers' => ['sometimes', 'nullable', 'array', 'min:1', "max:{$maxServers}"],
            'allowed_servers.*' => ['required', 'integer', 'exists:servers,id'],
            'rate_limit' => ['sometimes', 'nullable', 'integer', 'min:1', "max:{$maxRateLimit}"],
            'expires_at' => ['sometimes', 'nullable', 'date', 'after:now'],
            'revoked' => ['sometimes', 'boolean'],
        ];
    }

    public function after(): array
    {
        return [
            function (Validator $validator): void {
                /** @var ApiKey|null $apiKey */
                $apiKey = $this->route('apiKey');
                $owner = $apiKey?->user ?? $this->user();

                if ($apiKey === null || $owner === null) {
                    return;
                }

                if ($apiKey->type === ApiKey::TYPE_CLIENT && is_array($this->input('allowed_servers')) && ! $owner->is_admin) {
                    $serverIds = array_map('intval', $this->input('allowed_servers'));
                    $accessibleCount = Server::query()
                        ->whereIn('id', $serverIds)
                        ->where(function ($query) use ($owner): void {
                            $query->where('user_id', $owner->id)
                                ->orWhereHas('serverUsers', fn ($sub) => $sub->where('user_id', $owner->id));
                        })
                        ->count();

                    if ($accessibleCount !== count(array_unique($serverIds))) {
                        $validator->errors()->add(
                            'allowed_servers',
                            'You can only scope an API key to servers the key owner can access.',
                        );
                    }
                }
            },
        ];
    }
}
