<?php

use App\Models\Passkey;
use App\Models\User;
use App\Support\WebAuthn\Base64Url;
use Inertia\Testing\AssertableInertia as Assert;
use Laravel\Fortify\Features;

beforeEach(function () {
    $this->withSession(['auth.password_confirmed_at' => time()]);
});

test('security page includes registered passkeys', function () {
    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => true,
    ]);

    $user = User::factory()->create();
    $passkey = Passkey::factory()
        ->for($user)
        ->create([
            'name' => 'MacBook Touch ID',
        ]);

    $this->actingAs($user)
        ->withSession(['auth.password_confirmed_at' => time()])
        ->get(route('security.edit'))
        ->assertInertia(
            fn (Assert $page) => $page
                ->component('settings/security')
                ->where('passkeys.0.id', $passkey->id)
                ->where('passkeys.0.name', 'MacBook Touch ID'),
        );
});

test('authenticated users can request passkey registration options', function () {
    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => false,
    ]);

    $user = User::factory()->create();

    $response = $this->actingAs($user)->getJson(route('passkeys.create'));

    $response
        ->assertOk()
        ->assertJsonPath('publicKey.rp.name', config('app.name'))
        ->assertJsonPath('publicKey.user.name', $user->email)
        ->assertJsonPath('publicKey.authenticatorSelection.userVerification', 'required');

    expect(session('passkeys.registration.challenge'))->not->toBeEmpty();
});

test('passkey registration ignores spoofed host and forwarded headers', function () {
    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => false,
    ]);
    config()->set('app.url', 'https://panel.example.test');
    config()->set('webauthn.rp_id', null);
    config()->set('webauthn.allowed_origins', []);

    $user = User::factory()->create();

    $this->actingAs($user)
        ->withHeaders([
            'Host' => 'evil.example.test',
            'X-Forwarded-Host' => 'evil.example.test',
            'X-Forwarded-Proto' => 'https',
        ])
        ->getJson(route('passkeys.create'))
        ->assertOk()
        ->assertJsonPath('publicKey.rp.id', 'panel.example.test');

    $challenge = session('passkeys.registration.challenge');
    $payload = makeRegistrationPayload(
        $challenge,
        'https://evil.example.test',
        'evil.example.test',
    );

    $this->actingAs($user)
        ->withHeaders([
            'Host' => 'evil.example.test',
            'X-Forwarded-Host' => 'evil.example.test',
            'X-Forwarded-Proto' => 'https',
        ])
        ->postJson(route('passkeys.store'), $payload)
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['passkey']);

    expect($user->fresh()->passkeys()->count())->toBe(0);
});

test('passkey registration rejects attestations without user verification', function () {
    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => false,
    ]);

    $user = User::factory()->create();
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->actingAs($user)->getJson(route('passkeys.create'))->assertOk();

    $challenge = session('passkeys.registration.challenge');
    $payload = makeRegistrationPayload($challenge, $origin, $rpId, flags: 0x41);

    $this->actingAs($user)
        ->postJson(route('passkeys.store'), $payload)
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['passkey']);

    expect($user->fresh()->passkeys()->count())->toBe(0);
});

test('passkey registration options require a recent password confirmation', function () {
    session()->forget('auth.password_confirmed_at');

    $user = User::factory()->create();

    $this->actingAs($user)
        ->getJson(route('passkeys.create'))
        ->assertStatus(423)
        ->assertJson(['message' => 'Password confirmation required.']);

    expect(session('passkeys.registration.challenge'))->toBeNull();
});

test('passkey management works after confirming the password via json', function () {
    session()->forget('auth.password_confirmed_at');

    $user = User::factory()->create();

    $this->actingAs($user)
        ->getJson(route('passkeys.create'))
        ->assertStatus(423);

    $this->actingAs($user)
        ->postJson(route('password.confirm.store'), ['password' => 'password'])
        ->assertCreated();

    $this->actingAs($user)
        ->getJson(route('passkeys.create'))
        ->assertOk()
        ->assertJsonPath('publicKey.user.name', $user->email);
});

test('authenticated users can register a passkey', function () {
    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => false,
    ]);

    $user = User::factory()->create();
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->actingAs($user)->getJson(route('passkeys.create'))->assertOk();

    $challenge = session('passkeys.registration.challenge');
    $payload = makeRegistrationPayload($challenge, $origin, $rpId);

    $this->actingAs($user)
        ->postJson(route('passkeys.store'), $payload)
        ->assertCreated()
        ->assertJsonPath('passkey.name', 'Passkey');

    $storedPasskey = $user->fresh()->passkeys()->first();

    expect($storedPasskey)
        ->not->toBeNull()
        ->and($storedPasskey->credential_id)
        ->toBe($payload['credential']['rawId']);
});

test('passkey registration requires a recent password confirmation', function () {
    $user = User::factory()->create();
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->actingAs($user)
        ->getJson(route('passkeys.create'))
        ->assertOk();

    $challenge = session('passkeys.registration.challenge');
    $payload = makeRegistrationPayload($challenge, $origin, $rpId);

    session()->forget('auth.password_confirmed_at');

    $this->actingAs($user)
        ->postJson(route('passkeys.store'), $payload)
        ->assertStatus(423);

    expect($user->fresh()->passkeys()->count())->toBe(0);
});

test('authenticated users can delete their own passkeys', function () {
    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => false,
    ]);

    $user = User::factory()->create();
    $passkey = Passkey::factory()->for($user)->create();

    $this->actingAs($user)
        ->delete(route('passkeys.destroy', $passkey))
        ->assertNoContent();

    $this->assertDatabaseMissing('passkeys', [
        'id' => $passkey->id,
    ]);
});

test('passkey deletion requires a recent password confirmation', function () {
    session()->forget('auth.password_confirmed_at');

    $user = User::factory()->create();
    $passkey = Passkey::factory()->for($user)->create();

    $this->actingAs($user)
        ->deleteJson(route('passkeys.destroy', $passkey))
        ->assertStatus(423);

    $this->assertDatabaseHas('passkeys', [
        'id' => $passkey->id,
    ]);
});

test('passkeys cannot be managed while impersonating another user', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();
    $passkey = Passkey::factory()->for($user)->create();

    $this->actingAs($user)
        ->withSession(['impersonator_id' => $admin->id])
        ->getJson(route('passkeys.create'))
        ->assertForbidden();

    expect(session('passkeys.registration.challenge'))->toBeNull();

    $this->actingAs($user)
        ->postJson(route('passkeys.store'), [
            'name' => 'Planted',
            'credential' => [],
        ])
        ->assertForbidden();

    $this->actingAs($user)
        ->deleteJson(route('passkeys.destroy', $passkey))
        ->assertForbidden();

    $this->assertDatabaseHas('passkeys', ['id' => $passkey->id]);
});

test('malicious CBOR attestation payloads are rejected cleanly with validation errors', function (string $attestationBytes) {
    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => false,
    ]);

    $user = User::factory()->create();
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->actingAs($user)->getJson(route('passkeys.create'))->assertOk();

    $challenge = session('passkeys.registration.challenge');
    $payload = makeRegistrationPayload($challenge, $origin, $rpId);
    $payload['credential']['response']['attestationObject'] = Base64Url::encode($attestationBytes);

    $this->actingAs($user)
        ->postJson(route('passkeys.store'), $payload)
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['passkey']);
})->with([
    'deeply nested arrays' => fn () => str_repeat("\x81", 1000)."\x00",
    'deeply nested tags' => fn () => str_repeat("\xc0", 1000)."\x00",
    'memory amplification array' => fn () => "\x99".pack('n', 2000).str_repeat("\x00", 2000),
    'illegal array map key' => fn () => "\xa1\x80\x00",
]);

test('oversized attestation payloads are rejected by request validation', function () {
    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => false,
    ]);

    $user = User::factory()->create();
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->actingAs($user)->getJson(route('passkeys.create'))->assertOk();

    $challenge = session('passkeys.registration.challenge');
    $payload = makeRegistrationPayload($challenge, $origin, $rpId);
    $payload['credential']['response']['attestationObject'] = str_repeat('A', 90000);

    $this->actingAs($user)
        ->postJson(route('passkeys.store'), $payload)
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['credential.response.attestationObject']);
});

/**
 * @return array{name: string, credential: array<string, mixed>}
 */
function makeRegistrationPayload(
    string $challenge,
    string $origin,
    string $rpId,
    int $flags = 0x45,
): array {
    $credentialId = random_bytes(32);
    $keyPair = openssl_pkey_new([
        'curve_name' => 'prime256v1',
        'private_key_type' => OPENSSL_KEYTYPE_EC,
    ]);
    $details = openssl_pkey_get_details($keyPair);

    $credentialPublicKey = cborMap([
        [cborUnsigned(1), cborUnsigned(2)],
        [cborUnsigned(3), cborNegative(7)],
        [cborNegative(1), cborUnsigned(1)],
        [cborNegative(2), cborBytes(str_pad($details['ec']['x'], 32, "\x00", STR_PAD_LEFT))],
        [cborNegative(3), cborBytes(str_pad($details['ec']['y'], 32, "\x00", STR_PAD_LEFT))],
    ]);

    $authenticatorData =
        hash('sha256', $rpId, true).
        chr($flags).
        pack('N', 0).
        str_repeat("\x00", 16).
        pack('n', strlen($credentialId)).
        $credentialId.
        $credentialPublicKey;

    $attestationObject = cborMap([
        [cborText('fmt'), cborText('none')],
        [cborText('attStmt'), cborMap([])],
        [cborText('authData'), cborBytes($authenticatorData)],
    ]);

    $clientDataJson = json_encode(
        [
            'challenge' => $challenge,
            'origin' => $origin,
            'type' => 'webauthn.create',
        ],
        JSON_THROW_ON_ERROR,
    );

    return [
        'name' => 'Passkey',
        'credential' => [
            'id' => Base64Url::encode($credentialId),
            'rawId' => Base64Url::encode($credentialId),
            'response' => [
                'attestationObject' => Base64Url::encode($attestationObject),
                'clientDataJSON' => Base64Url::encode($clientDataJson),
                'transports' => ['internal'],
            ],
            'type' => 'public-key',
        ],
    ];
}

function cborUnsigned(int $value): string
{
    return cborMajor(0, $value);
}

function cborNegative(int $absoluteValue): string
{
    return cborMajor(1, $absoluteValue - 1);
}

function cborBytes(string $value): string
{
    return cborMajor(2, strlen($value)).$value;
}

function cborText(string $value): string
{
    return cborMajor(3, strlen($value)).$value;
}

/**
 * @param  array<int, array{0: string, 1: string}>  $pairs
 */
function cborMap(array $pairs): string
{
    $encoded = cborMajor(5, count($pairs));

    foreach ($pairs as [$key, $value]) {
        $encoded .= $key.$value;
    }

    return $encoded;
}

function cborMajor(int $majorType, int $value): string
{
    if ($value < 24) {
        return chr(($majorType << 5) | $value);
    }

    if ($value < 256) {
        return chr(($majorType << 5) | 24).pack('C', $value);
    }

    if ($value < 65536) {
        return chr(($majorType << 5) | 25).pack('n', $value);
    }

    return chr(($majorType << 5) | 26).pack('N', $value);
}
