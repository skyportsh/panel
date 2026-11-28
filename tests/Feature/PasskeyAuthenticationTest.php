<?php

use App\Models\Passkey;
use App\Models\User;
use App\Support\WebAuthn\Base64Url;
use App\Support\WebAuthn\CoseKey;
use Inertia\Testing\AssertableInertia as Assert;

test('login screen exposes passkey support', function () {
    $this->get(route('login'))->assertInertia(
        fn (Assert $page) => $page
            ->component('auth/login')
            ->where('canUsePasskeys', true),
    );
});

test('guests can request passkey authentication options', function () {
    $response = $this->getJson(route('passkeys.authentication.create'));

    $response
        ->assertOk()
        ->assertJsonPath('publicKey.rpId', 'localhost')
        ->assertJsonPath('publicKey.userVerification', 'required');

    expect(session('passkeys.authentication.challenge'))->not->toBeEmpty();
});

test('passkey authentication options ignore spoofed host and forwarded headers', function () {
    config()->set('app.url', 'https://panel.example.test');
    config()->set('webauthn.rp_id', null);
    config()->set('webauthn.allowed_origins', []);

    $this->withHeaders([
        'Host' => 'evil.example.test',
        'X-Forwarded-Host' => 'attacker.example.test',
        'X-Forwarded-Proto' => 'http',
        'X-Forwarded-Port' => '8443',
    ])
        ->getJson(route('passkeys.authentication.create'))
        ->assertOk()
        ->assertJsonPath('publicKey.rpId', 'panel.example.test')
        ->assertJsonPath('publicKey.userVerification', 'required');
});

test('users can authenticate with a registered passkey', function () {
    $user = User::factory()->create();
    [$privateKey, $passkey] = storedPasskeyFor($user);
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->getJson(route('passkeys.authentication.create'))->assertOk();

    $challenge = session('passkeys.authentication.challenge');
    $payload = makeAuthenticationPayload(
        $challenge,
        $origin,
        $rpId,
        $passkey,
        $privateKey,
    );

    $this->postJson(route('passkeys.authentication.store'), $payload)
        ->assertOk()
        ->assertJsonStructure(['redirect']);

    $this->assertAuthenticatedAs($user);
    expect($passkey->fresh()->last_used_at)->not->toBeNull();
});

test('passkey authentication rejects assertions forged via spoofed host or forwarded headers', function () {
    config()->set('app.url', 'https://panel.example.test');
    config()->set('webauthn.rp_id', null);
    config()->set('webauthn.allowed_origins', []);

    $user = User::factory()->create();
    [$privateKey, $passkey] = storedPasskeyFor($user);

    $this->withHeaders([
        'Host' => 'evil.example.test',
        'X-Forwarded-Host' => 'evil.example.test',
        'X-Forwarded-Proto' => 'https',
    ])
        ->getJson(route('passkeys.authentication.create'))
        ->assertOk();

    $challenge = session('passkeys.authentication.challenge');
    $payload = makeAuthenticationPayload(
        $challenge,
        'https://evil.example.test',
        'evil.example.test',
        $passkey,
        $privateKey,
    );

    $this->withHeaders([
        'Host' => 'evil.example.test',
        'X-Forwarded-Host' => 'evil.example.test',
        'X-Forwarded-Proto' => 'https',
    ])
        ->postJson(route('passkeys.authentication.store'), $payload)
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['passkey']);

    $this->assertGuest();
});

test('passkey authentication rejects assertions without user verification and does not bypass TOTP 2FA', function () {
    $user = User::factory()->create([
        'two_factor_secret' => encrypt('JBSWY3DPEHPK3PXP'),
        'two_factor_confirmed_at' => now(),
    ]);
    [$privateKey, $passkey] = storedPasskeyFor($user);
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->getJson(route('passkeys.authentication.create'))->assertOk();

    $challenge = session('passkeys.authentication.challenge');
    $payload = makeAuthenticationPayload(
        $challenge,
        $origin,
        $rpId,
        $passkey,
        $privateKey,
        flags: 0x01,
    );

    $this->postJson(route('passkeys.authentication.store'), $payload)
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['passkey']);

    $this->assertGuest();
});

test('passkey authentication with user verification succeeds for users with TOTP 2FA enabled', function () {
    $user = User::factory()->create([
        'two_factor_secret' => encrypt('JBSWY3DPEHPK3PXP'),
        'two_factor_confirmed_at' => now(),
    ]);
    [$privateKey, $passkey] = storedPasskeyFor($user);
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->getJson(route('passkeys.authentication.create'))->assertOk();

    $challenge = session('passkeys.authentication.challenge');
    $payload = makeAuthenticationPayload(
        $challenge,
        $origin,
        $rpId,
        $passkey,
        $privateKey,
        flags: 0x05,
    );

    $this->postJson(route('passkeys.authentication.store'), $payload)
        ->assertOk()
        ->assertJsonStructure(['redirect']);

    $this->assertAuthenticatedAs($user);
});

test('passkey authentication rejects cross-origin assertions', function () {
    $user = User::factory()->create();
    [$privateKey, $passkey] = storedPasskeyFor($user);
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->getJson(route('passkeys.authentication.create'))->assertOk();

    $challenge = session('passkeys.authentication.challenge');
    $payload = makeAuthenticationPayload(
        $challenge,
        $origin,
        $rpId,
        $passkey,
        $privateKey,
        flags: 0x05,
        crossOrigin: true,
    );

    $this->postJson(route('passkeys.authentication.store'), $payload)
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['passkey']);

    $this->assertGuest();
});

test('passkey authentication supports explicit webauthn rp_id and allowed_origins config', function () {
    config()->set('app.url', 'https://internal.example.test');
    config()->set('webauthn.rp_id', 'example.test');
    config()->set('webauthn.allowed_origins', ['https://panel.example.test']);

    $user = User::factory()->create();
    [$privateKey, $passkey] = storedPasskeyFor($user);

    $this->getJson(route('passkeys.authentication.create'))
        ->assertOk()
        ->assertJsonPath('publicKey.rpId', 'example.test');

    $challenge = session('passkeys.authentication.challenge');
    $payload = makeAuthenticationPayload(
        $challenge,
        'https://panel.example.test',
        'example.test',
        $passkey,
        $privateKey,
    );

    $this->postJson(route('passkeys.authentication.store'), $payload)
        ->assertOk();

    $this->assertAuthenticatedAs($user);
});

test('malicious CBOR in authentication authenticatorData is rejected cleanly', function () {
    $user = User::factory()->create();
    [$privateKey, $passkey] = storedPasskeyFor($user);
    $origin = rtrim((string) config('app.url'), '/');
    $rpId = parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost';

    $this->getJson(route('passkeys.authentication.create'))->assertOk();

    $challenge = session('passkeys.authentication.challenge');
    $payload = makeAuthenticationPayload(
        $challenge,
        $origin,
        $rpId,
        $passkey,
        $privateKey,
    );

    $maliciousAuthData = hash('sha256', $rpId, true)
        .chr(0x41)
        .pack('N', 1)
        .str_repeat("\x00", 16)
        .pack('n', 1)
        .'x'
        .str_repeat("\x81", 1000)."\x00";

    $payload['credential']['response']['authenticatorData'] = Base64Url::encode($maliciousAuthData);

    $this->postJson(route('passkeys.authentication.store'), $payload)
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['passkey']);

    $this->assertGuest();
});

/**
 * @return array{0: string, 1: Passkey}
 */
function storedPasskeyFor(User $user): array
{
    $keyPair = openssl_pkey_new([
        'curve_name' => 'prime256v1',
        'private_key_type' => OPENSSL_KEYTYPE_EC,
    ]);

    openssl_pkey_export($keyPair, $privateKey);

    $details = openssl_pkey_get_details($keyPair);
    $credentialId = random_bytes(32);
    $publicKey = CoseKey::toPem([
        1 => 2,
        3 => -7,
        -1 => 1,
        -2 => str_pad($details['ec']['x'], 32, "\x00", STR_PAD_LEFT),
        -3 => str_pad($details['ec']['y'], 32, "\x00", STR_PAD_LEFT),
    ]);

    $passkey = Passkey::factory()
        ->for($user)
        ->create([
            'counter' => 0,
            'credential_id' => Base64Url::encode($credentialId),
            'name' => 'iPhone Passkey',
            'public_key' => $publicKey,
        ]);

    return [$privateKey, $passkey];
}

/**
 * @param  array{credential_id: string}|Passkey  $passkey
 * @return array{credential: array<string, mixed>, remember: bool}
 */
function makeAuthenticationPayload(
    string $challenge,
    string $origin,
    string $rpId,
    Passkey $passkey,
    string $privateKey,
    int $flags = 0x05,
    bool $crossOrigin = false,
): array {
    $authenticatorData = hash('sha256', $rpId, true).chr($flags).pack('N', 1);

    $clientData = [
        'challenge' => $challenge,
        'origin' => $origin,
        'type' => 'webauthn.get',
    ];

    if ($crossOrigin) {
        $clientData['crossOrigin'] = true;
    }

    $clientDataJson = json_encode($clientData, JSON_THROW_ON_ERROR);

    openssl_sign(
        $authenticatorData.hash('sha256', $clientDataJson, true),
        $signature,
        $privateKey,
        OPENSSL_ALGO_SHA256,
    );

    return [
        'credential' => [
            'id' => $passkey->credential_id,
            'rawId' => $passkey->credential_id,
            'response' => [
                'authenticatorData' => Base64Url::encode($authenticatorData),
                'clientDataJSON' => Base64Url::encode($clientDataJson),
                'signature' => Base64Url::encode($signature),
                'userHandle' => null,
            ],
            'type' => 'public-key',
        ],
        'remember' => true,
    ];
}
