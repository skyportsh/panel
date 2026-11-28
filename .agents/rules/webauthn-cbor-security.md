# WebAuthn & CBOR Security

Enforces bounded recursion, memory-amplification caps, strict integer/key safety, and graceful validation errors when decoding untrusted WebAuthn/CBOR payloads.

## When this applies

- Modifying `CborDecoder`, `PasskeyService`, `CoseKey`, `Base64Url`, or passkey request validation (`StorePasskeyRequest`, `PasskeyAuthenticationRequest`).

## Rules

- **CRITICAL**: NEVER recurse in `CborDecoder::decodeItem()` (arrays, maps, or semantic tags/major type 6) without enforcing `CborDecoder::MAX_DEPTH`.
- **CRITICAL**: ALWAYS enforce `CborDecoder::MAX_PAYLOAD_BYTES`, `CborDecoder::MAX_ITEMS`, and remaining-bytes pre-checks (`$length > $remaining` / `intdiv($remaining, 2)`) before allocating or looping in `readBytes()`, `readArray()`, and `readMap()`.
- **CRITICAL**: NEVER allow 8-byte CBOR uint64 values with the high bit set (`0x80`) to wrap into signed negative PHP integers; reject values exceeding `PHP_INT_MAX`.
- **NEVER** accept non-`int|string` or duplicate keys in `CborDecoder::readMap()` (prevents `TypeError` on array keys, silent `bool`/`null` coercion, and key-smuggling).
- **ALWAYS** catch `\InvalidArgumentException` from `Base64Url`, `CborDecoder`, and `CoseKey` in `PasskeyService` and rethrow `ValidationException` (HTTP 422), backed by explicit `max:` bounds in passkey Form Requests.
- **ALWAYS** cover depth, item-budget, container-length, uint64-overflow, map-key, and endpoint 422 regressions in `tests/Unit/CborDecoderTest.php`, `tests/Feature/PasskeyManagementTest.php`, and `tests/Feature/PasskeyAuthenticationTest.php`.
