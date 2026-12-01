<?php

namespace App\Http\Requests\Client;

use App\Http\Requests\Client\Concerns\AuthorizesClientServerRequest;
use App\Models\ServerUser;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class UpdateServerGeneralRequest extends FormRequest
{
    use AuthorizesClientServerRequest;

    public function authorize(): bool
    {
        return $this->authorizeClientServerPermission(ServerUser::PERMISSION_SETTINGS_RENAME);
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'name' => ['required', 'string', 'max:255'],
        ];
    }

    /**
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'name.required' => 'Please enter a server name.',
        ];
    }
}
