<?php

namespace App\Http\Requests\Client;

use App\Http\Requests\Client\Concerns\AuthorizesClientServerRequest;
use App\Models\ServerUser;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class StoreServerDatabaseRequest extends FormRequest
{
    use AuthorizesClientServerRequest;

    public function authorize(): bool
    {
        return $this->authorizeClientServerPermission(ServerUser::PERMISSION_DATABASE_CREATE);
    }

    protected function prepareForValidation(): void
    {
        $remote = $this->input('remote');

        if (! is_string($remote) || trim($remote) === '') {
            $this->merge(['remote' => '%']);
        } else {
            $this->merge(['remote' => trim($remote)]);
        }

        if (is_string($this->input('database'))) {
            $this->merge(['database' => trim($this->input('database'))]);
        }
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'database' => ['required', 'string', 'min:1', 'max:48', 'regex:/\A[A-Za-z0-9_]+\z/'],
            'remote' => [
                'required',
                'string',
                'max:255',
                'regex:/\A(?:%|localhost|[A-Za-z0-9._%-]+)\z/',
                static function (string $attribute, mixed $value, \Closure $fail): void {
                    if (is_string($value) && str_contains($value, '..')) {
                        $fail('The allowed connections host cannot contain consecutive dots.');
                    }
                },
            ],
            'database_host_id' => ['required', 'integer', 'exists:database_hosts,id'],
        ];
    }

    /**
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'database.required' => 'Please enter a database name.',
            'database.max' => 'The database name may not exceed 48 characters.',
            'database.regex' => 'The database name may only contain letters, numbers, and underscores.',
            'remote.regex' => 'The allowed connections host contains invalid characters.',
            'database_host_id.required' => 'Please select a database host.',
            'database_host_id.exists' => 'Please select a valid database host.',
        ];
    }
}
