<?php

namespace App\Http\Requests\Client;

use App\Http\Requests\Client\Concerns\AuthorizesClientServerRequest;
use App\Models\ServerUser;
use App\Support\ServerPowerState;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;

class StoreServerPowerRequest extends FormRequest
{
    use AuthorizesClientServerRequest;

    public function authorize(): bool
    {
        $signal = $this->input('signal');

        if ($signal === ServerPowerState::REINSTALL) {
            return $this->authorizeClientServerOwnerOrAdmin('control.reinstall');
        }

        if (is_string($signal)) {
            $requiredPermission = ServerUser::permissionForPowerSignal($signal);

            if ($requiredPermission !== null) {
                return $this->authorizeClientServerPermission($requiredPermission);
            }
        }

        foreach ([
            ServerUser::PERMISSION_CONTROL_START,
            ServerUser::PERMISSION_CONTROL_STOP,
            ServerUser::PERMISSION_CONTROL_RESTART,
            ServerUser::PERMISSION_CONTROL_KILL,
        ] as $permission) {
            if ($this->authorizeClientServerPermission($permission)) {
                return true;
            }
        }

        return $this->authorizeClientServerOwnerOrAdmin('control.reinstall');
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'signal' => [
                'required',
                'string',
                Rule::in(ServerPowerState::actions()),
            ],
        ];
    }
}
