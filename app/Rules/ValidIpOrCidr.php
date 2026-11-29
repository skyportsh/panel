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
     * @param  Closure(string, ?string=): PotentiallyTranslatedString  $fail
     */
    public function validate(string $attribute, mixed $value, Closure $fail): void
    {
        if (! self::isValid($value)) {
            $fail('The :attribute must be a valid IPv4, IPv6, or CIDR address.');
        }
    }
}
