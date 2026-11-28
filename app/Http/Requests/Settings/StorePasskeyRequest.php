<?php

namespace App\Http\Requests\Settings;

use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class StorePasskeyRequest extends FormRequest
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
            'name' => ['nullable', 'string', 'max:100'],
            'credential' => ['required', 'array'],
            'credential.id' => ['required', 'string', 'max:2048'],
            'credential.rawId' => ['required', 'string', 'max:2048'],
            'credential.type' => ['required', 'string', 'in:public-key'],
            'credential.response' => ['required', 'array'],
            'credential.response.attestationObject' => ['required', 'string', 'max:87384'],
            'credential.response.clientDataJSON' => ['required', 'string', 'max:16384'],
            'credential.response.transports' => ['nullable', 'array'],
            'credential.response.transports.*' => ['string'],
        ];
    }
}
