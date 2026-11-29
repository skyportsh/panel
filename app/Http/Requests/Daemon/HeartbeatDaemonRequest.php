<?php

namespace App\Http\Requests\Daemon;

use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Foundation\Http\FormRequest;

class HeartbeatDaemonRequest extends FormRequest
{
    public function authorize(): bool
    {
        return true;
    }

    /**
     * @return array<string, ValidationRule|array<mixed>|string>
     */
    public function rules(): array
    {
        return [
            'uuid' => ['required', 'uuid'],
            'version' => ['required', 'string', 'max:50'],
            'protocol_version' => ['required', 'integer', 'min:1'],
            'system' => ['nullable', 'array'],
            'system.os' => ['nullable', 'string', 'max:128'],
            'system.kernel_version' => ['nullable', 'string', 'max:128'],
            'system.arch' => ['nullable', 'string', 'max:64'],
            'system.cpu_threads' => ['nullable', 'integer', 'min:1', 'max:65535'],
            'system.memory_mb' => ['nullable', 'integer', 'min:1', 'max:104857600'],
            'system.docker_version' => ['nullable', 'string', 'max:128'],
            'system.cgroup_driver' => ['nullable', 'string', 'max:64'],
            'system.cgroup_version' => ['nullable', 'string', 'max:32'],
            'system.storage_driver' => ['nullable', 'string', 'max:64'],
            'system.containers_running' => ['nullable', 'integer', 'min:0', 'max:1000000'],
            'system.containers_stopped' => ['nullable', 'integer', 'min:0', 'max:1000000'],
            'system.containers_total' => ['nullable', 'integer', 'min:0', 'max:1000000'],
        ];
    }
}
