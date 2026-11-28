<?php

namespace App\Support\WebAuthn;

class CborDecoder
{
    public const MAX_PAYLOAD_BYTES = 65536;

    public const MAX_DEPTH = 32;

    public const MAX_ITEMS = 1024;

    /**
     * @return array{value: mixed, bytes: int}
     */
    public static function decodeFirst(string $payload): array
    {
        if (strlen($payload) > self::MAX_PAYLOAD_BYTES) {
            throw new \InvalidArgumentException(
                'CBOR payload exceeds maximum allowed size.',
            );
        }

        $offset = 0;
        $itemCount = 0;
        $value = self::decodeItem($payload, $offset, 0, $itemCount);

        return [
            'value' => $value,
            'bytes' => $offset,
        ];
    }

    private static function decodeItem(
        string $payload,
        int &$offset,
        int $depth,
        int &$itemCount,
    ): mixed {
        if ($depth > self::MAX_DEPTH) {
            throw new \InvalidArgumentException(
                'CBOR payload exceeds maximum nesting depth.',
            );
        }

        $itemCount++;

        if ($itemCount > self::MAX_ITEMS) {
            throw new \InvalidArgumentException(
                'CBOR payload exceeds maximum item count.',
            );
        }

        if (! isset($payload[$offset])) {
            throw new \InvalidArgumentException(
                'Unexpected end of CBOR payload.',
            );
        }

        $initialByte = ord($payload[$offset]);
        $offset++;

        $majorType = $initialByte >> 5;
        $additionalInformation = $initialByte & 0x1F;

        if ($majorType === 7) {
            return self::readSimpleValue($additionalInformation);
        }

        $length = self::readLength($payload, $offset, $additionalInformation);

        return match ($majorType) {
            0 => $length,
            1 => -1 - $length,
            2 => self::readBytes($payload, $offset, $length),
            3 => self::readText($payload, $offset, $length),
            4 => self::readArray($payload, $offset, $length, $depth, $itemCount),
            5 => self::readMap($payload, $offset, $length, $depth, $itemCount),
            6 => self::decodeItem($payload, $offset, $depth + 1, $itemCount),
            default => throw new \InvalidArgumentException(
                'Unsupported CBOR major type.',
            ),
        };
    }

    private static function readLength(
        string $payload,
        int &$offset,
        int $additionalInformation,
    ): int {
        return match (true) {
            $additionalInformation < 24 => $additionalInformation,
            $additionalInformation === 24 => self::readUnsignedInteger(
                $payload,
                $offset,
                1,
            ),
            $additionalInformation === 25 => self::readUnsignedInteger(
                $payload,
                $offset,
                2,
            ),
            $additionalInformation === 26 => self::readUnsignedInteger(
                $payload,
                $offset,
                4,
            ),
            $additionalInformation === 27 => self::readUnsignedInteger(
                $payload,
                $offset,
                8,
            ),
            default => throw new \InvalidArgumentException(
                'Indefinite CBOR lengths are not supported.',
            ),
        };
    }

    private static function readUnsignedInteger(
        string $payload,
        int &$offset,
        int $length,
    ): int {
        $bytes = self::readBytes($payload, $offset, $length);

        if ($length === 8 && (ord($bytes[0]) & 0x80) !== 0) {
            throw new \InvalidArgumentException(
                'CBOR integer exceeds supported range.',
            );
        }

        $value = 0;

        foreach (unpack('C*', $bytes) as $byte) {
            $value = ($value << 8) | $byte;
        }

        return $value;
    }

    private static function readBytes(
        string $payload,
        int &$offset,
        int $length,
    ): string {
        $remaining = strlen($payload) - $offset;

        if ($length < 0 || $length > $remaining) {
            throw new \InvalidArgumentException(
                'Unexpected end of CBOR byte string.',
            );
        }

        $value = substr($payload, $offset, $length);
        $offset += $length;

        return $value;
    }

    private static function readText(
        string $payload,
        int &$offset,
        int $length,
    ): string {
        return self::readBytes($payload, $offset, $length);
    }

    /**
     * @return array<int, mixed>
     */
    private static function readArray(
        string $payload,
        int &$offset,
        int $length,
        int $depth,
        int &$itemCount,
    ): array {
        $remaining = strlen($payload) - $offset;

        if ($length < 0 || $length > $remaining) {
            throw new \InvalidArgumentException(
                'Unexpected end of CBOR array.',
            );
        }

        if ($length > self::MAX_ITEMS - $itemCount) {
            throw new \InvalidArgumentException(
                'CBOR payload exceeds maximum item count.',
            );
        }

        $items = [];

        for ($index = 0; $index < $length; $index++) {
            $items[] = self::decodeItem(
                $payload,
                $offset,
                $depth + 1,
                $itemCount,
            );
        }

        return $items;
    }

    /**
     * @return array<int|string, mixed>
     */
    private static function readMap(
        string $payload,
        int &$offset,
        int $length,
        int $depth,
        int &$itemCount,
    ): array {
        $remaining = strlen($payload) - $offset;

        if ($length < 0 || $length > intdiv($remaining, 2)) {
            throw new \InvalidArgumentException(
                'Unexpected end of CBOR map.',
            );
        }

        if ($length > intdiv(self::MAX_ITEMS - $itemCount, 2)) {
            throw new \InvalidArgumentException(
                'CBOR payload exceeds maximum item count.',
            );
        }

        $items = [];

        for ($index = 0; $index < $length; $index++) {
            $key = self::decodeItem(
                $payload,
                $offset,
                $depth + 1,
                $itemCount,
            );

            if (! is_int($key) && ! is_string($key)) {
                throw new \InvalidArgumentException(
                    'Unsupported CBOR map key type.',
                );
            }

            if (array_key_exists($key, $items)) {
                throw new \InvalidArgumentException(
                    'Duplicate CBOR map key.',
                );
            }

            $items[$key] = self::decodeItem(
                $payload,
                $offset,
                $depth + 1,
                $itemCount,
            );
        }

        return $items;
    }

    private static function readSimpleValue(int $additionalInformation): mixed
    {
        return match ($additionalInformation) {
            20 => false,
            21 => true,
            22 => null,
            default => throw new \InvalidArgumentException(
                'Unsupported CBOR simple value.',
            ),
        };
    }
}
