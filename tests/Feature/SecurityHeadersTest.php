<?php

use Illuminate\Support\Facades\Vite;

function withAvailableViteAssets(callable $callback): void
{
    if (is_file(public_path('build/manifest.json')) || is_file(public_path('hot'))) {
        $callback();

        return;
    }

    $hotFile = sys_get_temp_dir().DIRECTORY_SEPARATOR.'skyport-vite-hot-'.bin2hex(random_bytes(8));
    file_put_contents($hotFile, 'http://127.0.0.1:5173');
    Vite::useHotFile($hotFile);

    try {
        $callback();
    } finally {
        Vite::useHotFile(public_path('hot'));
        @unlink($hotFile);
    }
}

/**
 * @return array<string, string>
 */
function parseCspDirectives(string $header): array
{
    $directives = [];

    foreach (explode(';', $header) as $segment) {
        $segment = trim($segment);

        if ($segment === '') {
            continue;
        }

        $parts = preg_split('/\s+/', $segment, 2);
        $name = strtolower($parts[0]);
        $directives[$name] = $parts[1] ?? '';
    }

    return $directives;
}

test('web responses include secure headers and strict content security policy', function () {
    withAvailableViteAssets(function (): void {
        $response = $this->get('/login')
            ->assertOk()
            ->assertHeader(
                'Permissions-Policy',
                'camera=(), geolocation=(), microphone=()',
            )
            ->assertHeader(
                'Referrer-Policy',
                'strict-origin-when-cross-origin',
            )
            ->assertHeader('X-Content-Type-Options', 'nosniff')
            ->assertHeader('X-Frame-Options', 'DENY');

        $csp = (string) $response->headers->get('Content-Security-Policy');
        $directives = parseCspDirectives($csp);

        expect($directives)
            ->toHaveKey('default-src', "'self'")
            ->toHaveKey('img-src', "'self' data: blob: https://i.ibb.co")
            ->toHaveKey('connect-src', "'self' ws: wss:")
            ->toHaveKey('base-uri', "'self'")
            ->toHaveKey('form-action', "'self'")
            ->toHaveKey('frame-ancestors', "'none'")
            ->toHaveKey('object-src', "'none'");

        expect($directives)->toHaveKey('script-src');
        expect($directives['script-src'])
            ->not->toContain("'unsafe-inline'")
            ->not->toContain("'unsafe-eval'");

        expect(preg_match("/^'self' 'nonce-([A-Za-z0-9+\/=_-]{20,})'$/", $directives['script-src'], $nonceMatch))
            ->toBe(1);
        $nonce = $nonceMatch[1];

        expect($directives)->toHaveKey('style-src');
        expect($directives['style-src'])
            ->toContain("'self'")
            ->not->toContain("'nonce-");

        expect($directives)->toHaveKey('font-src');
        expect($directives['font-src'])->toContain("'self'");

        $html = (string) $response->getContent();
        preg_match_all('/<script\b([^>]*)>/i', $html, $scriptTags);

        $executableScripts = 0;

        foreach ($scriptTags[1] as $attributes) {
            if (preg_match('/\btype=["\']application\/json["\']/i', $attributes) === 1) {
                continue;
            }

            $executableScripts++;
            expect($attributes)->toContain("nonce=\"{$nonce}\"");
        }

        expect($executableScripts)->toBeGreaterThanOrEqual(2);
    });
});

test('web responses generate a unique csp nonce per request', function () {
    withAvailableViteAssets(function (): void {
        $first = $this->get('/login')->assertOk();
        $second = $this->get('/login')->assertOk();

        $firstDirectives = parseCspDirectives((string) $first->headers->get('Content-Security-Policy'));
        $secondDirectives = parseCspDirectives((string) $second->headers->get('Content-Security-Policy'));

        preg_match("/'nonce-([^']+)'/", $firstDirectives['script-src'], $firstMatch);
        preg_match("/'nonce-([^']+)'/", $secondDirectives['script-src'], $secondMatch);

        $firstNonce = $firstMatch[1] ?? '';
        $secondNonce = $secondMatch[1] ?? '';

        expect($firstNonce)->not->toBe('');
        expect($secondNonce)->not->toBe('');
        expect($firstNonce)->not->toBe($secondNonce);

        expect((string) $first->getContent())
            ->toContain("nonce=\"{$firstNonce}\"")
            ->not->toContain("nonce=\"{$secondNonce}\"");
        expect((string) $second->getContent())
            ->toContain("nonce=\"{$secondNonce}\"")
            ->not->toContain("nonce=\"{$firstNonce}\"");
    });
});

test('https web responses include strict transport security header', function () {
    withAvailableViteAssets(function (): void {
        $this->get('https://localhost/login')
            ->assertOk()
            ->assertHeader('Strict-Transport-Security', 'max-age=31536000; includeSubDomains');
    });
});
