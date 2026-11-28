<?php

namespace App\Support;

class AuditContext
{
    private ?string $action = null;

    /**
     * @var array<string, mixed>
     */
    private array $context = [];

    public function reset(): void
    {
        $this->action = null;
        $this->context = [];
    }

    /**
     * @param  array<string, mixed>  $context
     */
    public function put(array $context, ?string $action = null): void
    {
        $this->context = array_merge($this->context, $context);

        if ($action !== null && $action !== '') {
            $this->action = $action;
        }
    }

    /**
     * @return array{action: ?string, context: array<string, mixed>}
     */
    public function pull(): array
    {
        $data = [
            'action' => $this->action,
            'context' => $this->context,
        ];

        $this->reset();

        return $data;
    }
}
