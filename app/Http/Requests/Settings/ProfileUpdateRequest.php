<?php

namespace App\Http\Requests\Settings;

use App\Concerns\PasswordValidationRules;
use App\Concerns\ProfileValidationRules;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class ProfileUpdateRequest extends FormRequest
{
    use PasswordValidationRules;
    use ProfileValidationRules;

    /**
     * Prepare the data for validation.
     */
    protected function prepareForValidation(): void
    {
        $email = $this->input('email');

        if (is_string($email)) {
            $this->merge([
                'email' => mb_strtolower(trim($email)),
            ]);
        }
    }

    /**
     * Get the validation rules that apply to the request.
     *
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        $rules = $this->profileRules($this->user()->id);

        if ($this->isChangingEmail()) {
            $rules['current_password'] = $this->currentPasswordRules();
        }

        return $rules;
    }

    /**
     * Get custom validation error messages.
     *
     * @return array<string, string>
     */
    public function messages(): array
    {
        return [
            'current_password.required' => 'Your current password is required to change your email address.',
            'current_password.current_password' => 'The provided password does not match your current password.',
        ];
    }

    /**
     * Determine whether the request is changing the user's email address.
     */
    public function isChangingEmail(): bool
    {
        $submittedEmail = $this->input('email');

        if (! is_string($submittedEmail) || trim($submittedEmail) === '') {
            return false;
        }

        return mb_strtolower(trim($submittedEmail)) !== mb_strtolower((string) $this->user()->email);
    }
}
