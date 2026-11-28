<?php

namespace App\Models;

use Database\Factories\DatabaseHostFactory;
use Illuminate\Database\Eloquent\Attributes\Fillable;
use Illuminate\Database\Eloquent\Attributes\Hidden;
use Illuminate\Database\Eloquent\Factories\HasFactory;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;

#[
    Fillable([
        'name',
        'host',
        'port',
        'username',
        'password',
        'max_databases',
        'node_id',
    ]),
]
#[Hidden(['password'])]
class DatabaseHost extends Model
{
    /** @use HasFactory<DatabaseHostFactory> */
    use HasFactory;

    public function node(): BelongsTo
    {
        return $this->belongsTo(Node::class);
    }

    public function databases(): HasMany
    {
        return $this->hasMany(ServerDatabase::class);
    }

    public function hasCapacity(?int $currentCount = null): bool
    {
        if ($this->max_databases === null) {
            return true;
        }

        $count = $currentCount ?? ($this->databases_count ?? $this->databases()->count());

        return $count < $this->max_databases;
    }

    protected function casts(): array
    {
        return [
            'port' => 'integer',
            'max_databases' => 'integer',
            'node_id' => 'integer',
            'password' => 'encrypted',
        ];
    }
}
