<?php

namespace App\Http\Requests\Admin;

use App\Support\ServerVariables;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class UpdateServerStartupRequest extends FormRequest
{
    public function authorize(): bool
    {
        return $this->user()?->is_admin ?? false;
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'startup_command_override' => ['nullable', 'string', 'max:1000'],
            'docker_image_override' => ['nullable', 'string', 'max:500'],
            'variables' => ['sometimes', 'array'],
            ...ServerVariables::rules($this->route('server')->cargo),
        ];
    }

    /**
     * @return array<string, string>
     */
    public function attributes(): array
    {
        return ServerVariables::attributes($this->route('server')->cargo);
    }
}
