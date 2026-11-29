<?php

namespace App\Rules;

use Closure;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Translation\PotentiallyTranslatedString;

class ValidIpOrCidr implements ValidationRule
{
    public static function isValid(mixed $value): bool
    {
        if (! is_string($value) || $value === '' || strlen($value) > 49) {
            return false;
        }

        if (preg_match('/\s/', $value) === 1) {
            return false;
        }

        if (! str_contains($value, '/')) {
            return filter_var($value, FILTER_VALIDATE_IP) !== false;
        }

        $parts = explode('/', $value);

        if (count($parts) !== 2) {
            return false;
        }

        [$ip, $prefix] = $parts;

        if (preg_match('/\A(?:0|[1-9]\d{0,2})\z/', $prefix) !== 1) {
            return false;
        }

        $prefixInt = (int) $prefix;

        if (filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_IPV4) !== false) {
            return $prefixInt >= 0 && $prefixInt <= 32;
        }

        if (filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_IPV6) !== false) {
            return $prefixInt >= 0 && $prefixInt <= 128;
        }

        return false;
    }

    /**
     * Check whether every IP/CIDR entry in $childCidrs falls within at least one entry in $parentCidrs.
     *
     * @param  list<string>  $childCidrs
     * @param  list<string>  $parentCidrs
     */
    public static function isListContained(array $childCidrs, array $parentCidrs): bool
    {
        if ($parentCidrs === []) {
            return $childCidrs === [];
        }

        if ($childCidrs === []) {
            return false;
        }

        foreach ($childCidrs as $child) {
            $contained = false;

            foreach ($parentCidrs as $parent) {
                if (self::cidrContains($parent, $child)) {
                    $contained = true;
                    break;
                }
            }

            if (! $contained) {
                return false;
            }
        }

        return true;
    }

    public static function cidrContains(string $parentCidr, string $childCidr): bool
    {
        $parent = self::parseCidr($parentCidr);
        $child = self::parseCidr($childCidr);

        if ($parent === null || $child === null || $parent['bits'] !== $child['bits']) {
            return false;
        }

        if ($child['prefix'] < $parent['prefix']) {
            return false;
        }

        $prefix = $parent['prefix'];
        $fullBytes = intdiv($prefix, 8);
        $remainingBits = $prefix % 8;

        if ($fullBytes > 0 && substr($parent['binary'], 0, $fullBytes) !== substr($child['binary'], 0, $fullBytes)) {
            return false;
        }

        if ($remainingBits > 0) {
            $mask = (~((1 << (8 - $remainingBits)) - 1)) & 0xFF;
            if ((ord($parent['binary'][$fullBytes]) & $mask) !== (ord($child['binary'][$fullBytes]) & $mask)) {
                return false;
            }
        }

        return true;
    }

    /**
     * @return array{binary: string, prefix: int, bits: int}|null
     */
    private static function parseCidr(string $value): ?array
    {
        if (! self::isValid($value)) {
            return null;
        }

        if (str_contains($value, '/')) {
            [$ip, $prefix] = explode('/', $value, 2);
            $binary = @inet_pton($ip);

            if (! is_string($binary)) {
                return null;
            }

            $bits = strlen($binary) === 4 ? 32 : 128;

            return [
                'binary' => $binary,
                'prefix' => (int) $prefix,
                'bits' => $bits,
            ];
        }

        $binary = @inet_pton($value);

        if (! is_string($binary)) {
            return null;
        }

        $bits = strlen($binary) === 4 ? 32 : 128;

        return [
            'binary' => $binary,
            'prefix' => $bits,
            'bits' => $bits,
        ];
    }

    /**
     * @param  Closure(string, ?string=): PotentiallyTranslatedString  $fail
     */
    public function validate(string $attribute, mixed $value, Closure $fail): void
    {
        if (! self::isValid($value)) {
            $fail('The :attribute must be a valid IPv4, IPv6, or CIDR address.');
        }
    }
}
