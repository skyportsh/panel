<?php

namespace App\Http\Requests\Admin;

use App\Models\User;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;
use Illuminate\Validation\Validator;

class UpdateUserRequest extends FormRequest
{
    public function authorize(): bool
    {
        return $this->user()?->is_admin ?? false;
    }

    protected function prepareForValidation(): void
    {
        $email = $this->input('email');

        if (is_string($email)) {
            $this->merge(['email' => mb_strtolower(trim($email))]);
        }
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        $userId = $this->route('user')?->id;

        return [
            'name' => ['required', 'string', 'max:255'],
            'email' => [
                'required',
                'email',
                'max:255',
                Rule::unique('users', 'email')->ignore($userId),
            ],
        ];
    }

    /**
     * Changing an administrator's email from the admin panel would let any
     * admin (or a hijacked admin session) run a password reset into that
     * account, sidestepping the "cannot impersonate an administrator" rule
     * and the current-password check in profile settings.
     *
     * @return array<int, callable(Validator): void>
     */
    public function after(): array
    {
        return [
            function (Validator $validator): void {
                $target = $this->route('user');

                if (! $target instanceof User || ! $target->is_admin || ! $this->isChangingEmail()) {
                    return;
                }

                $validator->errors()->add(
                    'email',
                    $target->is($this->user())
                        ? 'Change your own email address from your profile settings.'
                        : 'You cannot change another administrator\'s email address.',
                );
            },
        ];
    }

    public function isChangingEmail(): bool
    {
        $target = $this->route('user');
        $email = $this->input('email');

        return $target instanceof User
            && is_string($email)
            && mb_strtolower(trim($email)) !== mb_strtolower((string) $target->email);
    }
}
