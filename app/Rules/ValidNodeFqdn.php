<?php

namespace App\Rules;

use Closure;
use Illuminate\Contracts\Validation\ValidationRule;
use Illuminate\Translation\PotentiallyTranslatedString;

class ValidNodeFqdn implements ValidationRule
{
    /**
     * Cloud metadata hostnames that must never be targeted as node endpoints.
     *
     * @var list<string>
     */
    private const BLOCKED_HOSTNAMES = [
        'metadata',
        'metadata.google.internal',
        'metadata.goog',
        'metadata.azure.com',
        'instance-data',
        'instance-data.ec2.internal',
    ];

    /**
     * Validate that a value is a safe hostname or IPv4 address suitable for a node daemon URL host.
     */
    public static function isValid(mixed $value): bool
    {
        if (! is_string($value) || $value === '' || strlen($value) > 253) {
            return false;
        }

        if (in_array(strtolower($value), self::BLOCKED_HOSTNAMES, true)) {
            return false;
        }

        if (preg_match('/\A\d{1,3}(?:\.\d{1,3}){3}\z/', $value) === 1) {
            if (filter_var($value, FILTER_VALIDATE_IP, FILTER_FLAG_IPV4) === false) {
                return false;
            }

            return ! self::isBlockedIpv4($value);
        }

        if (
            preg_match(
                '/\A[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*\z/',
                $value,
            ) !== 1
        ) {
            return false;
        }

        $labels = explode('.', $value);
        $lastLabel = $labels[count($labels) - 1];

        if (preg_match('/\A(?:\d+|0x[0-9a-f]+)\z/i', $lastLabel) === 1) {
            return false;
        }

        return true;
    }

    /**
     * Run the validation rule.
     *
     * @param  Closure(string, ?string=): PotentiallyTranslatedString  $fail
     */
    public function validate(string $attribute, mixed $value, Closure $fail): void
    {
        if (! self::isValid($value)) {
            $fail('The :attribute must be a valid hostname or IPv4 address without scheme, port, or path.');
        }
    }

    private static function isBlockedIpv4(string $ip): bool
    {
        $packed = ip2long($ip);

        if ($packed === false) {
            return true;
        }

        $unsigned = $packed & 0xFFFFFFFF;

        // Block 169.254.0.0/16 (link-local / cloud metadata IMDS) and 0.0.0.0/8 (unspecified).
        return ($unsigned & 0xFFFF0000) === 0xA9FE0000
            || ($unsigned & 0xFF000000) === 0x00000000;
    }
}
