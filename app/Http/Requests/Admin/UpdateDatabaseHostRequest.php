<?php

namespace App\Http\Requests\Admin;

use App\Models\DatabaseHost;
use App\Rules\ValidNodeFqdn;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;

class UpdateDatabaseHostRequest extends FormRequest
{
    public function authorize(): bool
    {
        return $this->user()?->is_admin ?? false;
    }

    protected function prepareForValidation(): void
    {
        if ($this->input('max_databases') === '') {
            $this->merge(['max_databases' => null]);
        }

        if ($this->input('node_id') === '') {
            $this->merge(['node_id' => null]);
        }

        if ($this->input('password') === '') {
            $this->merge(['password' => null]);
        }
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        /** @var DatabaseHost|null $databaseHost */
        $databaseHost = $this->route('databaseHost');

        return [
            'name' => [
                'required',
                'string',
                'max:255',
                Rule::unique('database_hosts', 'name')->ignore($databaseHost?->id),
            ],
            'host' => ['required', 'string', 'max:253', new ValidNodeFqdn],
            'port' => ['required', 'integer', 'between:1,65535'],
            'username' => ['required', 'string', 'max:255'],
            'password' => ['nullable', 'string', 'max:1024'],
            'max_databases' => ['nullable', 'integer', 'min:0'],
            'node_id' => ['nullable', 'integer', 'exists:nodes,id'],
        ];
    }

    /**
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'name.required' => 'Please enter a database host name.',
            'name.unique' => 'That database host name is already in use.',
            'host.required' => 'Please enter a host address or IP.',
            'port.between' => 'The port must be between 1 and 65535.',
            'username.required' => 'Please enter a database username.',
            'max_databases.min' => 'The maximum database limit must be 0 or greater.',
            'node_id.exists' => 'Please choose a valid node.',
        ];
    }
}
