<?php

namespace App\Models;

use Database\Factories\ServerDatabaseFactory;
use Illuminate\Database\Eloquent\Attributes\Fillable;
use Illuminate\Database\Eloquent\Attributes\Hidden;
use Illuminate\Database\Eloquent\Factories\HasFactory;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

#[
    Fillable([
        'server_id',
        'database_host_id',
        'name',
        'database',
        'username',
        'remote',
        'password',
    ]),
]
#[Hidden(['password'])]
class ServerDatabase extends Model
{
    /** @use HasFactory<ServerDatabaseFactory> */
    use HasFactory;

    public function server(): BelongsTo
    {
        return $this->belongsTo(Server::class);
    }

    public function host(): BelongsTo
    {
        return $this->belongsTo(DatabaseHost::class, 'database_host_id');
    }

    protected function casts(): array
    {
        return [
            'server_id' => 'integer',
            'database_host_id' => 'integer',
            'password' => 'encrypted',
        ];
    }
}
