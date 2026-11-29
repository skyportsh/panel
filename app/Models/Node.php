<?php

namespace App\Models;

use App\Rules\ValidNodeFqdn;
use Database\Factories\NodeFactory;
use Illuminate\Database\Eloquent\Attributes\Fillable;
use Illuminate\Database\Eloquent\Factories\HasFactory;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Database\Eloquent\Relations\HasOne;
use InvalidArgumentException;

#[
    Fillable([
        'name',
        'location_id',
        'fqdn',
        'daemon_port',
        'sftp_port',
        'use_ssl',
    ]),
]
class Node extends Model
{
    /** @use HasFactory<NodeFactory> */
    use HasFactory;

    public function location(): BelongsTo
    {
        return $this->belongsTo(Location::class);
    }

    public function credential(): HasOne
    {
        return $this->hasOne(NodeCredential::class);
    }

    public function servers(): HasMany
    {
        return $this->hasMany(Server::class);
    }

    public function allocations(): HasMany
    {
        return $this->hasMany(Allocation::class);
    }

    public function databaseHosts(): HasMany
    {
        return $this->hasMany(DatabaseHost::class);
    }

    public function isOnline(): bool
    {
        if ($this->status === 'draft' || $this->status === 'configured') {
            return false;
        }

        return $this->last_seen_at !== null
            && $this->last_seen_at->isAfter(now()->subMinutes(2));
    }

    public function connectionStatus(): string
    {
        if ($this->status === 'draft' || $this->status === 'configured') {
            return $this->status;
        }

        return $this->isOnline() ? 'online' : 'offline';
    }

    /**
     * Build a validated daemon endpoint URL for this node.
     *
     * @throws InvalidArgumentException
     */
    public function daemonUrl(string $path, bool $websocket = false): string
    {
        if (! ValidNodeFqdn::isValid($this->fqdn)) {
            throw new InvalidArgumentException('The node has an invalid FQDN.');
        }

        if ($this->daemon_port < 1 || $this->daemon_port > 65535) {
            throw new InvalidArgumentException('The node has an invalid daemon port.');
        }

        if (
            ! str_starts_with($path, '/')
            || str_starts_with($path, '//')
            || preg_match('/[\r\n\0]/', $path) === 1
        ) {
            throw new InvalidArgumentException('The daemon endpoint path is invalid.');
        }

        $scheme = $websocket
            ? ($this->use_ssl ? 'wss' : 'ws')
            : ($this->use_ssl ? 'https' : 'http');

        $url = sprintf('%s://%s:%d%s', $scheme, $this->fqdn, $this->daemon_port, $path);
        $parsed = parse_url($url);

        if (
            ! is_array($parsed)
            || ($parsed['scheme'] ?? null) !== $scheme
            || ($parsed['host'] ?? null) !== $this->fqdn
            || ($parsed['port'] ?? null) !== $this->daemon_port
            || isset($parsed['user'])
            || isset($parsed['pass'])
            || isset($parsed['fragment'])
        ) {
            throw new InvalidArgumentException('The constructed daemon URL failed validation.');
        }

        return $url;
    }

    protected function casts(): array
    {
        return [
            'daemon_port' => 'integer',
            'sftp_port' => 'integer',
            'use_ssl' => 'boolean',
            'enrolled_at' => 'datetime',
            'last_seen_at' => 'datetime',
            'system_info' => 'array',
        ];
    }
}
