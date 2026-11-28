<?php

namespace App\Support\WebAuthn;

use App\Models\Passkey;
use App\Models\User;
use Illuminate\Contracts\Auth\StatefulGuard;
use Illuminate\Contracts\Session\Session;
use Illuminate\Validation\ValidationException;

class PasskeyService
{
    private const REGISTRATION_SESSION_KEY = 'passkeys.registration';

    private const AUTHENTICATION_SESSION_KEY = 'passkeys.authentication';

    /**
     * @return array{publicKey: array<string, mixed>}
     */
    public function registrationOptions(
        User $user,
        Session $session,
    ): array {
        $rpId = $this->configuredRpId();
        $challenge = Base64Url::encode(random_bytes(32));

        $session->put(self::REGISTRATION_SESSION_KEY, [
            'challenge' => $challenge,
            'rp_id' => $rpId,
            'user_id' => $user->getKey(),
        ]);

        return [
            'publicKey' => [
                'attestation' => 'none',
                'authenticatorSelection' => [
                    'residentKey' => 'required',
                    'userVerification' => 'required',
                ],
                'challenge' => $challenge,
                'excludeCredentials' => $user
                    ->passkeys()
                    ->get(['credential_id', 'transports'])
                    ->map(
                        fn (Passkey $passkey): array => [
                            'id' => $passkey->credential_id,
                            'transports' => $passkey->transports ?? [],
                            'type' => 'public-key',
                        ],
                    )
                    ->values()
                    ->all(),
                'pubKeyCredParams' => [
                    ['alg' => -7, 'type' => 'public-key'],
                    ['alg' => -257, 'type' => 'public-key'],
                ],
                'rp' => [
                    'id' => $rpId,
                    'name' => config('app.name'),
                ],
                'timeout' => 60000,
                'user' => [
                    'displayName' => $user->name,
                    'id' => Base64Url::encode((string) $user->getKey()),
                    'name' => $user->email,
                ],
            ],
        ];
    }

    /**
     * @param  array{name?: ?string, credential: array<string, mixed>}  $payload
     */
    public function register(
        User $user,
        Session $session,
        array $payload,
    ): Passkey {
        $registrationSession = $session->pull(self::REGISTRATION_SESSION_KEY);
        $rpId = $this->configuredRpId();
        $allowedOrigins = $this->allowedOrigins();

        if (
            ! is_array($registrationSession) ||
            ($registrationSession['user_id'] ?? null) !== $user->getKey() ||
            ! is_string($registrationSession['challenge'] ?? null) ||
            ! is_string($registrationSession['rp_id'] ?? null) ||
            ! hash_equals($rpId, $registrationSession['rp_id'])
        ) {
            throw ValidationException::withMessages([
                'passkey' => 'Your passkey setup session has expired. Try again.',
            ]);
        }

        $credential = $payload['credential'];

        try {
            $clientDataJson = Base64Url::decode(
                $credential['response']['clientDataJSON'],
            );
        } catch (\InvalidArgumentException) {
            throw $this->validationException(
                'passkey',
                'The passkey response was invalid.',
            );
        }

        $clientData = json_decode($clientDataJson, true);

        if (! is_array($clientData)) {
            throw $this->validationException(
                'passkey',
                'The passkey response was invalid.',
            );
        }

        $this->assertClientData(
            $clientData,
            'webauthn.create',
            $registrationSession['challenge'],
            $allowedOrigins,
        );

        try {
            $attestationObject = Base64Url::decode(
                $credential['response']['attestationObject'],
            );
            $attestation = CborDecoder::decodeFirst($attestationObject)['value'];
        } catch (\InvalidArgumentException) {
            throw $this->validationException(
                'passkey',
                'The passkey attestation was invalid.',
            );
        }

        if (
            ! is_array($attestation) ||
            ! isset($attestation['authData']) ||
            ! is_string($attestation['authData'])
        ) {
            throw $this->validationException(
                'passkey',
                'The passkey attestation was invalid.',
            );
        }

        $authenticatorData = $this->parseAuthenticatorData(
            $attestation['authData'],
            true,
        );
        $this->assertRpIdHash($authenticatorData['rpIdHash'], $rpId);
        $this->assertUserVerificationFlags($authenticatorData['flags']);

        $credentialId = Base64Url::encode($authenticatorData['credentialId']);

        try {
            $rawId = Base64Url::encode(Base64Url::decode($credential['rawId']));
        } catch (\InvalidArgumentException) {
            throw $this->validationException(
                'passkey',
                'The passkey identifier did not match the attestation.',
            );
        }

        if (! hash_equals($credentialId, $rawId)) {
            throw $this->validationException(
                'passkey',
                'The passkey identifier did not match the attestation.',
            );
        }

        if (Passkey::query()->where('credential_id', $credentialId)->exists()) {
            throw $this->validationException(
                'passkey',
                'This passkey has already been registered.',
            );
        }

        try {
            $publicKey = CoseKey::toPem(
                $authenticatorData['credentialPublicKey'],
            );
        } catch (\InvalidArgumentException) {
            throw $this->validationException(
                'passkey',
                'The credential public key was invalid.',
            );
        }

        return $user->passkeys()->create([
            'aaguid' => $this->formatAaguid($authenticatorData['aaguid']),
            'counter' => $authenticatorData['signCount'],
            'credential_id' => $credentialId,
            'name' => $this->passkeyName($user, $payload['name'] ?? null),
            'public_key' => $publicKey,
            'transports' => $credential['response']['transports'] ?? [],
        ]);
    }

    /**
     * @return array{publicKey: array<string, mixed>}
     */
    public function authenticationOptions(Session $session): array
    {
        $rpId = $this->configuredRpId();
        $challenge = Base64Url::encode(random_bytes(32));

        $session->put(self::AUTHENTICATION_SESSION_KEY, [
            'challenge' => $challenge,
            'rp_id' => $rpId,
        ]);

        return [
            'publicKey' => [
                'allowCredentials' => [],
                'challenge' => $challenge,
                'rpId' => $rpId,
                'timeout' => 60000,
                'userVerification' => 'required',
            ],
        ];
    }

    /**
     * @param  array{credential: array<string, mixed>, remember?: bool}  $payload
     */
    public function authenticate(
        StatefulGuard $guard,
        Session $session,
        array $payload,
    ): User {
        $authenticationSession = $session->pull(
            self::AUTHENTICATION_SESSION_KEY,
        );
        $rpId = $this->configuredRpId();
        $allowedOrigins = $this->allowedOrigins();

        if (
            ! is_array($authenticationSession) ||
            ! is_string($authenticationSession['challenge'] ?? null) ||
            ! is_string($authenticationSession['rp_id'] ?? null) ||
            ! hash_equals($rpId, $authenticationSession['rp_id'])
        ) {
            throw ValidationException::withMessages([
                'passkey' => 'Your passkey sign-in session has expired. Try again.',
            ]);
        }

        $credential = $payload['credential'];

        try {
            $credentialId = Base64Url::encode(
                Base64Url::decode($credential['rawId']),
            );
            $clientDataJson = Base64Url::decode(
                $credential['response']['clientDataJSON'],
            );
            $authenticatorDataBinary = Base64Url::decode(
                $credential['response']['authenticatorData'],
            );
            $signature = Base64Url::decode($credential['response']['signature']);
        } catch (\InvalidArgumentException) {
            throw $this->validationException(
                'passkey',
                'The passkey response was invalid.',
            );
        }

        $passkey = Passkey::query()
            ->with('user')
            ->where('credential_id', $credentialId)
            ->first();

        if ($passkey === null || $passkey->user === null) {
            throw $this->validationException(
                'passkey',
                'We could not find a matching passkey.',
            );
        }

        $clientData = json_decode($clientDataJson, true);

        if (! is_array($clientData)) {
            throw $this->validationException(
                'passkey',
                'The passkey response was invalid.',
            );
        }

        $this->assertClientData(
            $clientData,
            'webauthn.get',
            $authenticationSession['challenge'],
            $allowedOrigins,
        );

        $authenticatorData = $this->parseAuthenticatorData(
            $authenticatorDataBinary,
            false,
        );
        $this->assertRpIdHash($authenticatorData['rpIdHash'], $rpId);
        $this->assertUserVerificationFlags($authenticatorData['flags']);

        $signedBytes =
            $authenticatorDataBinary.hash('sha256', $clientDataJson, true);
        $verification = openssl_verify(
            $signedBytes,
            $signature,
            $passkey->public_key,
            OPENSSL_ALGO_SHA256,
        );

        if ($verification !== 1) {
            throw $this->validationException(
                'passkey',
                'The passkey signature could not be verified.',
            );
        }

        if (
            $authenticatorData['signCount'] > 0 &&
            $authenticatorData['signCount'] <= $passkey->counter
        ) {
            throw $this->validationException(
                'passkey',
                'This passkey response could not be trusted.',
            );
        }

        if ($passkey->user->isSuspended()) {
            throw $this->validationException(
                'passkey',
                'This account is suspended.',
            );
        }

        $passkey
            ->forceFill([
                'counter' => max(
                    $passkey->counter,
                    $authenticatorData['signCount'],
                ),
                'last_used_at' => now(),
            ])
            ->save();

        $session->forget(['login.id', 'login.remember']);
        $guard->login($passkey->user, (bool) ($payload['remember'] ?? false));
        $session->regenerate();

        return $passkey->user;
    }

    /**
     * @return array{
     *     rpIdHash: string,
     *     flags: int,
     *     signCount: int,
     *     aaguid: ?string,
     *     credentialId: ?string,
     *     credentialPublicKey: array<int|string, mixed>|null
     * }
     */
    private function parseAuthenticatorData(
        string $payload,
        bool $requireAttestedCredentialData,
    ): array {
        if (strlen($payload) < 37) {
            throw $this->validationException(
                'passkey',
                'The authenticator data was incomplete.',
            );
        }

        $offset = 0;
        $rpIdHash = substr($payload, $offset, 32);
        $offset += 32;

        $flags = ord($payload[$offset]);
        $offset++;

        $signCount = unpack('N', substr($payload, $offset, 4))[1];
        $offset += 4;

        $result = [
            'aaguid' => null,
            'credentialId' => null,
            'credentialPublicKey' => null,
            'flags' => $flags,
            'rpIdHash' => $rpIdHash,
            'signCount' => $signCount,
        ];

        if (($flags & 0x40) !== 0x40) {
            if ($requireAttestedCredentialData) {
                throw $this->validationException(
                    'passkey',
                    'The authenticator data did not contain a credential.',
                );
            }

            return $result;
        }

        if (strlen($payload) < $offset + 18) {
            throw $this->validationException(
                'passkey',
                'The authenticator attestation data was incomplete.',
            );
        }

        $aaguid = substr($payload, $offset, 16);
        $offset += 16;

        $credentialLength = unpack('n', substr($payload, $offset, 2))[1];
        $offset += 2;

        $credentialId = substr($payload, $offset, $credentialLength);
        $offset += $credentialLength;

        if (strlen($credentialId) !== $credentialLength) {
            throw $this->validationException(
                'passkey',
                'The authenticator credential data was invalid.',
            );
        }

        try {
            $credentialPublicKey = CborDecoder::decodeFirst(
                substr($payload, $offset),
            )['value'];
        } catch (\InvalidArgumentException) {
            throw $this->validationException(
                'passkey',
                'The credential public key was invalid.',
            );
        }

        if (! is_array($credentialPublicKey)) {
            throw $this->validationException(
                'passkey',
                'The credential public key was invalid.',
            );
        }

        $result['aaguid'] = $aaguid;
        $result['credentialId'] = $credentialId;
        $result['credentialPublicKey'] = $credentialPublicKey;

        return $result;
    }

    /**
     * @param  array<string, mixed>  $clientData
     * @param  array<int, string>  $expectedOrigins
     */
    private function assertClientData(
        array $clientData,
        string $expectedType,
        string $expectedChallenge,
        array $expectedOrigins,
    ): void {
        if (($clientData['type'] ?? null) !== $expectedType) {
            throw $this->validationException(
                'passkey',
                'The passkey response type was invalid.',
            );
        }

        $clientChallenge = $clientData['challenge'] ?? null;

        if (
            ! is_string($clientChallenge) ||
            ! hash_equals($expectedChallenge, $clientChallenge)
        ) {
            throw $this->validationException(
                'passkey',
                'The passkey challenge did not match.',
            );
        }

        if (($clientData['crossOrigin'] ?? false) !== false) {
            throw $this->validationException(
                'passkey',
                'Cross-origin passkey responses are not allowed.',
            );
        }

        $clientOrigin = $clientData['origin'] ?? null;

        if (! is_string($clientOrigin)) {
            throw $this->validationException(
                'passkey',
                'The passkey response came from an unexpected origin.',
            );
        }

        $normalizedClientOrigin = $this->normalizeOrigin($clientOrigin, true);

        if (
            $normalizedClientOrigin === '' ||
            ! in_array($normalizedClientOrigin, $expectedOrigins, true)
        ) {
            throw $this->validationException(
                'passkey',
                'The passkey response came from an unexpected origin.',
            );
        }
    }

    private function assertRpIdHash(string $rpIdHash, string $rpId): void
    {
        if (! hash_equals(hash('sha256', $rpId, true), $rpIdHash)) {
            throw $this->validationException(
                'passkey',
                'The passkey response targeted an unexpected relying party.',
            );
        }
    }

    private function assertUserVerificationFlags(int $flags): void
    {
        if (($flags & 0x01) !== 0x01) {
            throw $this->validationException(
                'passkey',
                'The passkey response did not prove user presence.',
            );
        }

        if (($flags & 0x04) !== 0x04) {
            throw $this->validationException(
                'passkey',
                'The passkey response did not prove user verification.',
            );
        }
    }

    private function configuredRpId(): string
    {
        $configured = config('webauthn.rp_id');

        if (is_string($configured) && trim($configured) !== '') {
            $rpId = strtolower(trim($configured));
        } else {
            $host = parse_url((string) config('app.url'), PHP_URL_HOST);
            $rpId = is_string($host) ? strtolower(trim($host)) : '';
        }

        if (
            $rpId === '' ||
            preg_match('/^[a-z0-9.-]+$/', $rpId) !== 1 ||
            str_starts_with($rpId, '.') ||
            str_ends_with($rpId, '.') ||
            str_contains($rpId, '..')
        ) {
            throw $this->validationException(
                'passkey',
                'Passkey relying party configuration is invalid.',
            );
        }

        return $rpId;
    }

    /**
     * @return array<int, string>
     */
    private function allowedOrigins(): array
    {
        $configured = config('webauthn.allowed_origins', []);
        $hasExplicitOrigins = is_array($configured) && $configured !== [];
        $origins = [];

        if ($hasExplicitOrigins) {
            foreach ($configured as $origin) {
                if (! is_string($origin)) {
                    continue;
                }

                $normalized = $this->normalizeOrigin($origin, false);

                if ($normalized !== '') {
                    $origins[] = $normalized;
                }
            }
        } else {
            $appOrigin = $this->normalizeOrigin((string) config('app.url'), false);

            if ($appOrigin !== '') {
                $origins[] = $appOrigin;
            }
        }

        $origins = array_values(array_unique($origins));

        if ($origins === []) {
            throw $this->validationException(
                'passkey',
                'Passkey origin configuration is invalid.',
            );
        }

        return $origins;
    }

    private function passkeyName(User $user, ?string $name): string
    {
        $label = trim((string) $name);

        if ($label !== '') {
            return $label;
        }

        return 'Passkey '.($user->passkeys()->count() + 1);
    }

    private function formatAaguid(?string $aaguid): ?string
    {
        if ($aaguid === null) {
            return null;
        }

        $hex = bin2hex($aaguid);

        if ($hex === str_repeat('0', 32)) {
            return null;
        }

        return sprintf(
            '%s-%s-%s-%s-%s',
            substr($hex, 0, 8),
            substr($hex, 8, 4),
            substr($hex, 12, 4),
            substr($hex, 16, 4),
            substr($hex, 20, 12),
        );
    }

    private function validationException(
        string $field,
        string $message,
    ): ValidationException {
        return ValidationException::withMessages([$field => $message]);
    }

    private function normalizeOrigin(
        string $origin,
        bool $strictClientOrigin = false,
    ): string {
        $candidate = $strictClientOrigin ? $origin : trim($origin);

        if ($candidate === '' || $candidate !== trim($candidate)) {
            return '';
        }

        $parts = parse_url($candidate);

        if (
            $parts === false ||
            ! isset($parts['scheme'], $parts['host']) ||
            isset($parts['user']) ||
            isset($parts['pass']) ||
            isset($parts['query']) ||
            isset($parts['fragment'])
        ) {
            return '';
        }

        $path = $parts['path'] ?? '';

        if ($strictClientOrigin && $path !== '') {
            return '';
        }

        $scheme = strtolower($parts['scheme']);

        if (! in_array($scheme, ['http', 'https'], true)) {
            return '';
        }

        $host = strtolower($parts['host']);
        $port = $parts['port'] ?? null;
        $defaultPort = match ($scheme) {
            'http' => 80,
            'https' => 443,
        };

        return sprintf(
            '%s://%s%s',
            $scheme,
            $host,
            $port !== null && $port !== $defaultPort ? ':'.$port : '',
        );
    }
}
