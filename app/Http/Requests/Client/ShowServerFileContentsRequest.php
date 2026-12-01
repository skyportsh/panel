<?php

namespace App\Http\Requests\Client;

use App\Http\Requests\Client\Concerns\AuthorizesClientServerRequest;
use App\Models\ServerUser;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class ShowServerFileContentsRequest extends FormRequest
{
    use AuthorizesClientServerRequest;

    public function authorize(): bool
    {
        return $this->authorizeClientServerPermission(ServerUser::PERMISSION_FILE_READ);
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'path' => ['required', 'string', 'max:4096'],
        ];
    }

    /**
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'path.required' => 'Please choose a file to open.',
        ];
    }
}
