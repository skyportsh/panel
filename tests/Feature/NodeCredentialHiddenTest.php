<?php

use App\Models\NodeCredential;

test('node credential secrets are never serialized', function () {
    $credential = new NodeCredential([
        'node_id' => 1,
        'enrollment_token_hash' => str_repeat('a', 64),
        'daemon_secret_hash' => str_repeat('b', 64),
        'daemon_callback_token' => 'super-secret-callback',
    ]);

    $serialized = $credential->toArray();
    $json = $credential->toJson();

    expect($serialized)->not->toHaveKeys(['daemon_callback_token', 'daemon_secret_hash', 'enrollment_token_hash'])
        ->and($json)->not->toContain('super-secret-callback')
        ->and($json)->not->toContain(str_repeat('b', 64))
        ->and($json)->not->toContain(str_repeat('a', 64));
});
