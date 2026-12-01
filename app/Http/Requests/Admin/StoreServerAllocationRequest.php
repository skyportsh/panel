<?php

namespace App\Http\Requests\Admin;

use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class StoreServerAllocationRequest extends FormRequest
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
            'allocation_id' => ['nullable', 'integer', 'exists:allocations,id'],
        ];
    }

    /**
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'allocation_id.integer' => 'The selected allocation is invalid.',
            'allocation_id.exists' => 'The selected allocation is invalid.',
        ];
    }

    public function allocationId(): ?int
    {
        $allocationId = $this->validated('allocation_id');

        return $allocationId !== null ? (int) $allocationId : null;
    }
}
