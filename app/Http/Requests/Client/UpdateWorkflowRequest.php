<?php

namespace App\Http\Requests\Client;

use App\Http\Requests\Client\Concerns\AuthorizesClientServerRequest;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;

class UpdateWorkflowRequest extends FormRequest
{
    use AuthorizesClientServerRequest;

    public function authorize(): bool
    {
        return $this->authorizeClientServerOwnerOrAdmin('workflow.update');
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'name' => ['sometimes', 'string', 'max:255'],
            'enabled' => ['sometimes', 'boolean'],
            'nodes' => ['sometimes', 'array', 'max:100'],
            'nodes.*.id' => ['required_with:nodes', 'string', 'max:100'],
            'nodes.*.type' => ['required_with:nodes', 'string', Rule::in(['trigger', 'condition', 'action'])],
            'nodes.*.kind' => ['required_with:nodes', 'string', 'max:100'],
            'nodes.*.config' => ['sometimes', 'array'],
            'nodes.*.config.*' => ['string', 'max:5000'],
            'edges' => ['sometimes', 'array', 'max:200'],
        ];
    }

    /**
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'nodes.*.type.in' => 'Invalid node type.',
            'nodes.*.kind.required' => 'Each node must have a kind.',
            'nodes.*.config.*.max' => 'Node config values are too large.',
        ];
    }
}
