<?php

use App\Models\AppSetting;
use App\Models\User;
use App\Services\AppSettingsService;

function withIsolatedThemesDir(callable $callback): void
{
    $dir = sys_get_temp_dir().DIRECTORY_SEPARATOR.'skyport-themes-'.bin2hex(random_bytes(8));
    mkdir($dir, 0777, true);

    try {
        $callback($dir);
    } finally {
        foreach (glob($dir.DIRECTORY_SEPARATOR.'*') ?: [] as $file) {
            if (is_file($file)) {
                @unlink($file);
            }
        }

        @rmdir($dir);
    }
}

it('rejects path traversal and invalid theme identifiers on admin settings update', function (string $invalidTheme) {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->patch('/admin/settings', [
            'app_name' => 'Skyport',
            'theme' => $invalidTheme,
        ])
        ->assertSessionHasErrors('theme');

    expect(
        AppSetting::query()
            ->where('key', AppSettingsService::THEME_KEY)
            ->value('value'),
    )->toBeNull();
})->with([
    'parent traversal to composer' => '../../composer',
    'single parent traversal' => '../composer',
    'windows backslash traversal' => '..\\..\\composer',
    'nested slash' => 'themes/magma',
    'json extension' => 'magma.json',
    'nonexistent theme' => 'nonexistent-theme',
    'case mismatch' => 'MAGMA',
    'embedded null byte' => "mag\0ma",
    'css injection in id' => 'magma; } body { display: none',
]);

it('accepts valid themes and null theme on admin settings update', function (?string $theme, string $expectedStored) {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->patch('/admin/settings', [
            'app_name' => 'Skyport',
            'theme' => $theme,
        ])
        ->assertRedirect()
        ->assertSessionHasNoErrors();

    expect(
        AppSetting::query()
            ->where('key', AppSettingsService::THEME_KEY)
            ->value('value'),
    )->toBe($expectedStored);
})->with([
    'catppuccin' => ['catppuccin', 'catppuccin'],
    'numeric id' => ['1994', '1994'],
    'hyphenated id' => ['github-blue', 'github-blue'],
    'null falls back to default' => [null, AppSettingsService::DEFAULT_THEME],
]);

it('rejects invalid, case-mismatched, and malformed theme identifiers in AppSettingsService::setTheme', function (string $invalidTheme) {
    $service = app(AppSettingsService::class);

    expect(fn () => $service->setTheme($invalidTheme))
        ->toThrow(InvalidArgumentException::class);
})->with([
    '../../composer',
    '../.env',
    'MAGMA',
    "magma\0",
    "magma\n",
    'does-not-exist',
]);

it('rejects malformed theme files in AppSettingsService::setTheme', function () {
    withIsolatedThemesDir(function (string $dir): void {
        file_put_contents($dir.DIRECTORY_SEPARATOR.'broken.json', '{not valid json');
        file_put_contents($dir.DIRECTORY_SEPARATOR.'unnamed.json', json_encode(['variables' => ['brand' => '#112233']]));

        $service = new AppSettingsService($dir);

        expect(fn () => $service->setTheme('broken'))->toThrow(InvalidArgumentException::class);
        expect(fn () => $service->setTheme('unnamed'))->toThrow(InvalidArgumentException::class);
    });
});

it('blocks path traversal and case mismatches in theme readers and falls back safely when database value is tampered', function () {
    $service = app(AppSettingsService::class);

    expect($service->buildThemeCSS('../../composer'))->toBeNull();
    expect($service->themeVariables('../../composer'))->toBeNull();
    expect($service->themeFontLinks('../../composer'))->toBe([]);
    expect($service->buildThemeCSS('..\\..\\composer'))->toBeNull();
    expect($service->buildThemeCSS('MAGMA'))->toBeNull();

    AppSetting::query()->updateOrCreate(
        ['key' => AppSettingsService::THEME_KEY],
        ['value' => '../../composer'],
    );

    expect($service->theme())->toBe(AppSettingsService::DEFAULT_THEME);

    $this->get(route('login'))->assertSuccessful();
});

it('sanitizes CSS and style tag injection payloads in theme JSON files', function () {
    withIsolatedThemesDir(function (string $dir): void {
        $themeId = 'malicious-theme';
        $payload = [
            'name' => 'Malicious Theme',
            'description' => 'Test theme for CSS injection hardening.',
            'variables' => [
                'brand' => '#ff00aa',
                'background' => 'red; } </style><script>alert(1)</script><style>.x{--a:1',
                'accent' => 'url(https://evil.example/leak)',
                'foo: red; } body { display: none } .x { --bar' => '#112233',
            ],
            'light_variables' => [
                'background' => '@import url(https://evil.example/x.css)',
                'foreground' => '#111111',
            ],
            'radius' => '0; } body { background: url(https://evil.example) }',
            'fonts' => [
                'sans' => "'Inter'; } </style><script>alert(1)</script>",
                'heading' => "'Playfair Display', 'Georgia', serif",
                'mono' => "'JetBrains Mono', url(https://evil.example)",
            ],
            'swatches' => ['#ff00aa', 'url(https://evil.example)'],
        ];

        file_put_contents($dir.DIRECTORY_SEPARATOR."{$themeId}.json", json_encode($payload, JSON_PRETTY_PRINT));

        $service = new AppSettingsService($dir);
        $css = $service->buildThemeCSS($themeId);

        expect($css)->not->toBeNull();
        expect($css)->toContain('--brand: #ff00aa;');
        expect($css)->toContain('--foreground: #111111;');
        expect($css)->toContain("h1,h2,h3,h4,h5,h6 { font-family: 'Playfair Display', 'Georgia', serif; }");

        expect($css)->not->toContain('</style>');
        expect($css)->not->toContain('<script>');
        expect($css)->not->toContain('url(');
        expect($css)->not->toContain('@import');
        expect($css)->not->toContain('evil.example');
        expect($css)->not->toContain('display: none');
        expect($css)->not->toContain('--radius:');

        expect($service->themeVariables($themeId))->toBe(['brand' => '#ff00aa']);
        expect($service->themeFontLinks($themeId))->toBe([
            'https://fonts.googleapis.com/css2?family=Playfair+Display:wght@400;500;600;700&display=swap',
        ]);

        $listed = collect($service->availableThemes())->firstWhere('id', $themeId);
        expect($listed['swatches'])->toBe(['#ff00aa']);
    });
});

it('preserves vendor-prefixed system fonts like -apple-system in font stacks', function () {
    withIsolatedThemesDir(function (string $dir): void {
        $themeId = 'apple-system-theme';
        $payload = [
            'name' => 'Apple System Theme',
            'fonts' => [
                'sans' => "-apple-system, BlinkMacSystemFont, 'Inter', sans-serif",
            ],
        ];

        file_put_contents($dir.DIRECTORY_SEPARATOR."{$themeId}.json", json_encode($payload));

        $service = new AppSettingsService($dir);
        $css = $service->buildThemeCSS($themeId);

        expect($css)->toBe("body, button, input, select, textarea { font-family: -apple-system, BlinkMacSystemFont, 'Inter', sans-serif; }");
    });
});

it('prevents global 500 DoS when a theme JSON file is malformed or type-confused', function (string $rawContents) {
    withIsolatedThemesDir(function (string $dir) use ($rawContents): void {
        $themeId = 'malformed-theme';
        file_put_contents($dir.DIRECTORY_SEPARATOR."{$themeId}.json", $rawContents);

        $service = new AppSettingsService($dir);
        $this->app->instance(AppSettingsService::class, $service);

        expect($service->buildThemeCSS($themeId))->toBeNull();
        expect($service->themeVariables($themeId))->toBeNull();
        expect($service->themeFontLinks($themeId))->toBe([]);
        expect($service->availableThemes())->toBeArray();

        AppSetting::query()->updateOrCreate(
            ['key' => AppSettingsService::THEME_KEY],
            ['value' => $themeId],
        );

        $this->get(route('login'))->assertSuccessful();
    });
})->with([
    'invalid json' => '{broken json',
    'scalar json' => '"just a string"',
    'type confused fields' => json_encode([
        'name' => ['not', 'a', 'string'],
        'description' => ['nested'],
        'variables' => 'not-an-array',
        'light_variables' => 123,
        'radius' => ['0.5rem'],
        'fonts' => [
            'sans' => ['array'],
            'heading' => 42,
            'mono' => ['nested' => true],
        ],
        'swatches' => 'not-an-array',
    ]),
    'nested array in variables' => json_encode([
        'name' => 'Nested Vars',
        'variables' => ['brand' => ['nested']],
        'light_variables' => ['background' => ['nested']],
    ]),
]);

it('preserves all legitimate variables, radii, and fonts across every built-in theme', function () {
    $service = app(AppSettingsService::class);
    $themes = $service->availableThemes();

    expect($themes)->not->toBeEmpty();

    foreach ($themes as $theme) {
        $raw = json_decode((string) file_get_contents(storage_path("themes/{$theme['id']}.json")), true);
        $css = $service->buildThemeCSS($theme['id']);

        expect($css)->not->toBeNull();

        foreach (($raw['variables'] ?? []) as $key => $value) {
            expect($css)->toContain("--{$key}: {$value};");
        }

        foreach (($raw['light_variables'] ?? []) as $key => $value) {
            expect($css)->toContain("--{$key}: {$value};");
        }

        if (isset($raw['radius'])) {
            expect($css)->toContain("--radius: {$raw['radius']};");
        }

        foreach (['sans', 'heading', 'mono'] as $fontRole) {
            if (! empty($raw['fonts'][$fontRole])) {
                expect($css)->toContain($raw['fonts'][$fontRole]);
            }
        }
    }
});
