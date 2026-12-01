<?php

namespace App\Http\Requests\Client;

use App\Http\Requests\Client\Concerns\AuthorizesClientServerRequest;
use App\Models\ApiKey;
use App\Models\Server;
use App\Models\ServerUser;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class UpdateServerPrimaryAllocationRequest extends FormRequest
{
    use AuthorizesClientServerRequest;

    public function authorize(): bool
    {
        /** @var ApiKey|null $apiKey */
        $apiKey = $this->attributes->get('api_key');

        if ($apiKey instanceof ApiKey && $apiKey->type === ApiKey::TYPE_APPLICATION) {
            $user = $this->user();

            return $user !== null
                && $user->is_admin
                && $this->route('server') instanceof Server
                && $apiKey->hasPermission('admin.servers.update');
        }

        return $this->authorizeClientServerPermission(ServerUser::PERMISSION_ALLOCATION_UPDATE);
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'allocation_id' => ['required', 'integer', 'exists:allocations,id'],
        ];
    }

    /**
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'allocation_id.required' => 'Please select an allocation.',
            'allocation_id.exists' => 'The selected allocation is invalid.',
        ];
    }
}
