<?php

namespace App\Http\Requests\Client;

use App\Models\Server;
use App\Models\ServerUser;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;

class UpdateServerUserRequest extends FormRequest
{
    public function authorize(): bool
    {
        $server = $this->route('server');
        $user = $this->user();

        return $user !== null
            && $server instanceof Server
            && ($user->id === $server->user_id || $user->is_admin);
    }

    protected function prepareForValidation(): void
    {
        $permissions = $this->input('permissions');

        if (is_array($permissions)) {
            $this->merge([
                'permissions' => array_values(array_unique(array_filter(
                    $permissions,
                    static fn (mixed $permission): bool => is_string($permission) && $permission !== '',
                ))),
            ]);
        }
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'permissions' => ['required', 'array', 'min:1'],
            'permissions.*' => ['string', Rule::in(ServerUser::availablePermissions())],
        ];
    }

    /**
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'permissions.required' => 'Please select at least one permission.',
            'permissions.min' => 'Please select at least one permission.',
            'permissions.*.in' => 'One or more selected permissions are invalid.',
        ];
    }
}
