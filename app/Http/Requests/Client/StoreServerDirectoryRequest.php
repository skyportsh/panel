<?php

namespace App\Http\Requests\Client;

use App\Http\Requests\Client\Concerns\AuthorizesClientServerRequest;
use App\Models\ServerUser;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class StoreServerDirectoryRequest extends FormRequest
{
    use AuthorizesClientServerRequest;

    public function authorize(): bool
    {
        return $this->authorizeClientServerPermission(ServerUser::PERMISSION_FILE_CREATE);
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'path' => ['nullable', 'string', 'max:4096'],
            'name' => [
                'required',
                'string',
                'max:255',
                function (string $attribute, mixed $value, \Closure $fail): void {
                    if (
                        ! is_string($value) ||
                        str_contains($value, '/') ||
                        str_contains($value, '\\')
                    ) {
                        $fail('The directory name cannot contain path separators.');
                    }
                },
            ],
        ];
    }

    /**
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'name.required' => 'Please enter a directory name.',
        ];
    }
}
