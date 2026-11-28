<?php

namespace App\Http\Requests\Auth;

use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class PasskeyAuthenticationRequest extends FormRequest
{
    public function authorize(): bool
    {
        return true;
    }

    /**
     * Get the validation rules that apply to the request.
     *
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'remember' => ['nullable', 'boolean'],
            'credential' => ['required', 'array'],
            'credential.id' => ['required', 'string', 'max:2048'],
            'credential.rawId' => ['required', 'string', 'max:2048'],
            'credential.type' => ['required', 'string', 'in:public-key'],
            'credential.response' => ['required', 'array'],
            'credential.response.authenticatorData' => ['required', 'string', 'max:87384'],
            'credential.response.clientDataJSON' => ['required', 'string', 'max:16384'],
            'credential.response.signature' => ['required', 'string', 'max:2048'],
            'credential.response.userHandle' => ['nullable', 'string', 'max:2048'],
        ];
    }
}
