<?php

use App\Support\WebAuthn\CborDecoder;

it('decodes valid CBOR primitives, containers, tags, and tracks byte length', function () {
    $payload = "\xa3"
        ."\x61a\x01"
        ."\x61b\x20"
        ."\x61c\xc0\x83\xf4\xf5\xf6"
        .'TRAILING';

    $decoded = CborDecoder::decodeFirst($payload);

    expect($decoded['value'])->toBe([
        'a' => 1,
        'b' => -1,
        'c' => [false, true, null],
    ])->and($decoded['bytes'])->toBe(strlen($payload) - strlen('TRAILING'));
});

it('decodes 64-bit integer boundary values without float coercion', function () {
    $maxUnsigned = CborDecoder::decodeFirst("\x1b\x7f\xff\xff\xff\xff\xff\xff\xff");
    $minNegative = CborDecoder::decodeFirst("\x3b\x7f\xff\xff\xff\xff\xff\xff\xff");

    expect($maxUnsigned['value'])->toBe(PHP_INT_MAX)
        ->and($minNegative['value'])->toBe(PHP_INT_MIN);
});

it('allows nesting up to the configured maximum depth', function () {
    $nestedArrays = str_repeat("\x81", CborDecoder::MAX_DEPTH)."\x00";

    $decoded = CborDecoder::decodeFirst($nestedArrays);

    expect($decoded['bytes'])->toBe(CborDecoder::MAX_DEPTH + 1);
});

it('rejects payloads exceeding maximum nesting depth', function (string $payload) {
    expect(fn () => CborDecoder::decodeFirst($payload))
        ->toThrow(InvalidArgumentException::class, 'CBOR payload exceeds maximum nesting depth.');
})->with([
    'nested arrays at limit + 1' => fn () => str_repeat("\x81", CborDecoder::MAX_DEPTH + 1)."\x00",
    'deeply nested arrays (stack overflow vector)' => fn () => str_repeat("\x81", 10000)."\x00",
    'nested semantic tags' => fn () => str_repeat("\xc0", CborDecoder::MAX_DEPTH + 1)."\x00",
    'nested maps' => fn () => str_repeat("\xa1\x00", CborDecoder::MAX_DEPTH + 1)."\x00",
]);

it('rejects payloads exceeding maximum byte size', function () {
    $oversized = "\x5a".pack('N', CborDecoder::MAX_PAYLOAD_BYTES).str_repeat('A', CborDecoder::MAX_PAYLOAD_BYTES);

    expect(fn () => CborDecoder::decodeFirst($oversized))
        ->toThrow(InvalidArgumentException::class, 'CBOR payload exceeds maximum allowed size.');
});

it('allows arrays up to the maximum decoded item budget', function () {
    $count = CborDecoder::MAX_ITEMS - 1;
    $payload = "\x99".pack('n', $count).str_repeat("\x00", $count);

    $decoded = CborDecoder::decodeFirst($payload);

    expect($decoded['value'])->toHaveCount($count);
});

it('rejects memory amplification payloads exceeding maximum item count', function (string $payload) {
    expect(fn () => CborDecoder::decodeFirst($payload))
        ->toThrow(InvalidArgumentException::class, 'CBOR payload exceeds maximum item count.');
})->with([
    'flat array exceeding item cap' => fn () => "\x99".pack('n', CborDecoder::MAX_ITEMS).str_repeat("\x00", CborDecoder::MAX_ITEMS),
    'flat map exceeding item cap' => fn () => "\xb9".pack('n', intdiv(CborDecoder::MAX_ITEMS, 2) + 1)
        .str_repeat("\x00\x00", intdiv(CborDecoder::MAX_ITEMS, 2) + 1),
]);

it('rejects declared container and string lengths exceeding remaining bytes', function (string $payload, string $message) {
    expect(fn () => CborDecoder::decodeFirst($payload))
        ->toThrow(InvalidArgumentException::class, $message);
})->with([
    'huge declared array length' => ["\x9a\x7f\xff\xff\xff\x00", 'Unexpected end of CBOR array.'],
    'huge declared map length' => ["\xba\x7f\xff\xff\xff\x00\x00", 'Unexpected end of CBOR map.'],
    'huge declared byte string length' => ["\x5a\x7f\xff\xff\xff\x00", 'Unexpected end of CBOR byte string.'],
    'huge declared text string length' => ["\x7a\x7f\xff\xff\xff\x00", 'Unexpected end of CBOR byte string.'],
]);

it('rejects 64-bit unsigned integers that overflow signed php ints', function (string $payload) {
    expect(fn () => CborDecoder::decodeFirst($payload))
        ->toThrow(InvalidArgumentException::class, 'CBOR integer exceeds supported range.');
})->with([
    'unsigned int with high bit set' => "\x1b\x80\x00\x00\x00\x00\x00\x00\x00",
    'max uint64' => "\x1b\xff\xff\xff\xff\xff\xff\xff\xff",
    'negative int with high bit set' => "\x3b\x80\x00\x00\x00\x00\x00\x00\x00",
    'array length with high bit set' => "\x9b\x80\x00\x00\x00\x00\x00\x00\x00",
]);

it('rejects non-int and non-string CBOR map keys', function (string $payload) {
    expect(fn () => CborDecoder::decodeFirst($payload))
        ->toThrow(InvalidArgumentException::class, 'Unsupported CBOR map key type.');
})->with([
    'array map key' => "\xa1\x80\x00",
    'nested map key' => "\xa1\xa0\x00",
    'boolean map key' => "\xa1\xf5\x00",
    'null map key' => "\xa1\xf6\x00",
]);

it('rejects duplicate CBOR map keys', function (string $payload) {
    expect(fn () => CborDecoder::decodeFirst($payload))
        ->toThrow(InvalidArgumentException::class, 'Duplicate CBOR map key.');
})->with([
    'duplicate string key' => "\xa2\x61a\x01\x61a\x02",
    'duplicate integer key' => "\xa2\x01\x01\x01\x02",
    'numeric string colliding with integer key' => "\xa2\x01\x01\x611\x02",
]);

it('rejects indefinite lengths and unsupported simple values', function (string $payload) {
    expect(fn () => CborDecoder::decodeFirst($payload))
        ->toThrow(InvalidArgumentException::class);
})->with([
    'indefinite array' => "\x9f\xff",
    'unsupported simple value' => "\xf8\x20",
    'float16 value' => "\xf9\x3c\x00",
]);
