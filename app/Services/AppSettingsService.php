<?php

namespace App\Services;

use App\Models\AppSetting;
use Illuminate\Support\Facades\Schema;
use InvalidArgumentException;

class AppSettingsService
{
    public const DEFAULT_THEME = 'magma';

    public const THEME_ID_PATTERN = '/\A[a-zA-Z0-9_-]{1,64}\z/';

    public const APP_NAME_KEY = 'app_name';

    public const ANNOUNCEMENT_KEY = 'announcement';

    public const ANNOUNCEMENT_ENABLED_KEY = 'announcement_enabled';

    public const ANNOUNCEMENT_TYPE_KEY = 'announcement_type';

    public const ANNOUNCEMENT_DISMISSABLE_KEY = 'announcement_dismissable';

    public const ANNOUNCEMENT_ICON_KEY = 'announcement_icon';

    public const TELEMETRY_ENABLED_KEY = 'telemetry_enabled';

    public const ALLOCATIONS_ENABLED_KEY = 'allocations_enabled';

    public const ALLOCATIONS_LIMIT_KEY = 'allocations_limit';

    public const SFTP_IP_MODE_KEY = 'sftp_ip_mode';

    public const SFTP_IP_MODE_NODE_HOST = 'node_host';

    public const SFTP_IP_MODE_ALLOCATION_IP = 'allocation_ip';

    public const THEME_KEY = 'theme';

    public function __construct(
        private ?string $themesPath = null,
    ) {}

    /**
     * @return list<string>
     */
    public static function announcementIcons(): array
    {
        return [
            'megaphone',
            'bell',
            'info',
            'triangle-alert',
            'sparkles',
        ];
    }

    /**
     * @return list<string>
     */
    public static function sftpIpModes(): array
    {
        return [
            self::SFTP_IP_MODE_NODE_HOST,
            self::SFTP_IP_MODE_ALLOCATION_IP,
        ];
    }

    public function appName(): string
    {
        $fallback = (string) config('app.name', 'Skyport');

        if (! Schema::hasTable('app_settings')) {
            return $fallback;
        }

        return AppSetting::query()
            ->where('key', self::APP_NAME_KEY)
            ->value('value') ?:
            $fallback;
    }

    public function setAppName(string $appName): void
    {
        AppSetting::query()->updateOrCreate(
            ['key' => self::APP_NAME_KEY],
            ['value' => $appName],
        );

        config(['app.name' => $appName]);
    }

    public function announcement(): ?string
    {
        if (! Schema::hasTable('app_settings')) {
            return null;
        }

        if (! $this->announcementEnabled()) {
            return null;
        }

        return AppSetting::query()
            ->where('key', self::ANNOUNCEMENT_KEY)
            ->value('value');
    }

    public function announcementEnabled(): bool
    {
        if (! Schema::hasTable('app_settings')) {
            return false;
        }

        return AppSetting::query()
            ->where('key', self::ANNOUNCEMENT_ENABLED_KEY)
            ->value('value') === '1';
    }

    public function announcementIcon(): string
    {
        if (! Schema::hasTable('app_settings')) {
            return 'megaphone';
        }

        return $this->normalizeAnnouncementIcon(
            AppSetting::query()
                ->where('key', self::ANNOUNCEMENT_ICON_KEY)
                ->value('value'),
        );
    }

    public function setAnnouncement(?string $announcement): void
    {
        AppSetting::query()->updateOrCreate(
            ['key' => self::ANNOUNCEMENT_KEY],
            ['value' => $announcement ?? ''],
        );
    }

    public function announcementType(): string
    {
        if (! Schema::hasTable('app_settings')) {
            return 'information';
        }

        return AppSetting::query()
            ->where('key', self::ANNOUNCEMENT_TYPE_KEY)
            ->value('value') ?? 'information';
    }

    public function setAnnouncementType(string $type): void
    {
        AppSetting::query()->updateOrCreate(
            ['key' => self::ANNOUNCEMENT_TYPE_KEY],
            ['value' => $type],
        );
    }

    public function announcementDismissable(): bool
    {
        if (! Schema::hasTable('app_settings')) {
            return false;
        }

        return AppSetting::query()
            ->where('key', self::ANNOUNCEMENT_DISMISSABLE_KEY)
            ->value('value') === '1';
    }

    public function setAnnouncementDismissable(bool $dismissable): void
    {
        AppSetting::query()->updateOrCreate(
            ['key' => self::ANNOUNCEMENT_DISMISSABLE_KEY],
            ['value' => $dismissable ? '1' : '0'],
        );
    }

    public function setAnnouncementEnabled(bool $enabled): void
    {
        AppSetting::query()->updateOrCreate(
            ['key' => self::ANNOUNCEMENT_ENABLED_KEY],
            ['value' => $enabled ? '1' : '0'],
        );
    }

    public function setAnnouncementIcon(string $icon): void
    {
        AppSetting::query()->updateOrCreate(
            ['key' => self::ANNOUNCEMENT_ICON_KEY],
            ['value' => $this->normalizeAnnouncementIcon($icon)],
        );
    }

    public function telemetryEnabled(): bool
    {
        // Environment/config override takes precedence
        $configValue = config('telemetry.enabled');
        if ($configValue !== null && $configValue !== '') {
            return filter_var($configValue, FILTER_VALIDATE_BOOLEAN);
        }

        if (! Schema::hasTable('app_settings')) {
            return true;
        }

        $value = AppSetting::query()
            ->where('key', self::TELEMETRY_ENABLED_KEY)
            ->value('value');

        // Default to enabled if no setting has been stored yet
        return $value === null || $value === '1';
    }

    public function setTelemetryEnabled(bool $enabled): void
    {
        AppSetting::query()->updateOrCreate(
            ['key' => self::TELEMETRY_ENABLED_KEY],
            ['value' => $enabled ? '1' : '0'],
        );
    }

    public function allocationsEnabled(): bool
    {
        if (! Schema::hasTable('app_settings')) {
            return false;
        }

        return AppSetting::query()
            ->where('key', self::ALLOCATIONS_ENABLED_KEY)
            ->value('value') === '1';
    }

    public function setAllocationsEnabled(bool $enabled): void
    {
        AppSetting::query()->updateOrCreate(
            ['key' => self::ALLOCATIONS_ENABLED_KEY],
            ['value' => $enabled ? '1' : '0'],
        );
    }

    public function allocationsLimit(): int
    {
        if (! Schema::hasTable('app_settings')) {
            return 0;
        }

        $value = AppSetting::query()
            ->where('key', self::ALLOCATIONS_LIMIT_KEY)
            ->value('value');

        return $value !== null ? max(0, (int) $value) : 0;
    }

    public function setAllocationsLimit(int $limit): void
    {
        AppSetting::query()->updateOrCreate(
            ['key' => self::ALLOCATIONS_LIMIT_KEY],
            ['value' => (string) max(0, $limit)],
        );
    }

    public function sftpIpMode(): string
    {
        if (! Schema::hasTable('app_settings')) {
            return self::SFTP_IP_MODE_NODE_HOST;
        }

        $value = AppSetting::query()
            ->where('key', self::SFTP_IP_MODE_KEY)
            ->value('value');

        if (! is_string($value) || ! in_array($value, self::sftpIpModes(), true)) {
            return self::SFTP_IP_MODE_NODE_HOST;
        }

        return $value;
    }

    public function setSftpIpMode(string $mode): void
    {
        if (! in_array($mode, self::sftpIpModes(), true)) {
            throw new InvalidArgumentException("Invalid SFTP IP mode [{$mode}].");
        }

        AppSetting::query()->updateOrCreate(
            ['key' => self::SFTP_IP_MODE_KEY],
            ['value' => $mode],
        );
    }

    public function usesAllocationIpForSftp(): bool
    {
        return $this->sftpIpMode() === self::SFTP_IP_MODE_ALLOCATION_IP;
    }

    public function theme(): string
    {
        if (! Schema::hasTable('app_settings')) {
            return self::DEFAULT_THEME;
        }

        $value = AppSetting::query()
            ->where('key', self::THEME_KEY)
            ->value('value');

        if (! is_string($value) || ! $this->isValidThemeId($value)) {
            return self::DEFAULT_THEME;
        }

        return $value;
    }

    public function setTheme(string $theme): void
    {
        if (! in_array($theme, $this->availableThemeIds(), true)) {
            throw new InvalidArgumentException("Invalid theme [{$theme}].");
        }

        AppSetting::query()->updateOrCreate(
            ['key' => self::THEME_KEY],
            ['value' => $theme],
        );
    }

    public function isValidThemeId(string $themeId): bool
    {
        return preg_match(self::THEME_ID_PATTERN, $themeId) === 1;
    }

    /**
     * @return list<string>
     */
    public function availableThemeIds(): array
    {
        return array_values(array_column($this->availableThemes(), 'id'));
    }

    /**
     * @return array<int, array{id: string, name: string, description: string, swatches: list<string>}>
     */
    public function availableThemes(): array
    {
        $themesDir = realpath($this->themesDirectory());

        if ($themesDir === false || ! is_dir($themesDir)) {
            return [];
        }

        $files = glob($themesDir.DIRECTORY_SEPARATOR.'*.json');

        if ($files === false) {
            return [];
        }

        $prefix = rtrim($themesDir, DIRECTORY_SEPARATOR).DIRECTORY_SEPARATOR;
        $themes = [];

        foreach ($files as $file) {
            $resolved = realpath($file);

            if ($resolved === false || ! is_file($resolved) || ! str_starts_with($resolved, $prefix)) {
                continue;
            }

            $id = pathinfo($resolved, PATHINFO_FILENAME);

            if (! $this->isValidThemeId($id)) {
                continue;
            }

            $contents = @file_get_contents($resolved);

            if ($contents === false) {
                continue;
            }

            $data = json_decode($contents, true);

            if (! is_array($data) || ! isset($data['name']) || ! is_string($data['name']) || trim($data['name']) === '') {
                continue;
            }

            $description = isset($data['description']) && is_string($data['description'])
                ? $data['description']
                : '';

            $swatches = [];

            if (isset($data['swatches']) && is_array($data['swatches'])) {
                foreach ($data['swatches'] as $swatch) {
                    if (is_string($swatch) && $this->isValidCssVariableValue($swatch)) {
                        $swatches[] = trim($swatch);
                    }
                }
            }

            $themes[] = [
                'id' => $id,
                'name' => $data['name'],
                'description' => $description,
                'swatches' => $swatches,
            ];
        }

        usort($themes, function (array $a, array $b): int {
            $priority = ['magma' => 0, 'classic' => 1];
            $pa = $priority[$a['id']] ?? 99;
            $pb = $priority[$b['id']] ?? 99;

            return $pa <=> $pb ?: strcmp($a['name'], $b['name']);
        });

        return $themes;
    }

    /**
     * @return array<string, string>|null
     */
    public function themeVariables(?string $themeId = null): ?array
    {
        $data = $this->loadThemeData($themeId);

        if ($data === null || ! isset($data['variables']) || ! is_array($data['variables'])) {
            return null;
        }

        $sanitized = $this->sanitizeCssVariables($data['variables']);

        return $sanitized !== [] ? $sanitized : null;
    }

    /**
     * @return list<string>
     */
    public function themeFontLinks(?string $themeId = null): array
    {
        $data = $this->loadThemeData($themeId);

        if ($data === null || ! isset($data['fonts']) || ! is_array($data['fonts'])) {
            return [];
        }

        $validFonts = [];

        foreach ($data['fonts'] as $font) {
            if (! is_string($font)) {
                continue;
            }

            $sanitized = $this->sanitizeCssFontFamily($font);

            if ($sanitized !== null) {
                $validFonts[] = $sanitized;
            }
        }

        if ($validFonts === []) {
            return [];
        }

        $fontMap = [
            'IBM Plex Sans' => 'https://fonts.googleapis.com/css2?family=IBM+Plex+Sans:wght@400;500;600;700&display=swap',
            'IBM Plex Mono' => 'https://fonts.googleapis.com/css2?family=IBM+Plex+Mono:wght@400;500;600&display=swap',
            'JetBrains Mono' => 'https://fonts.googleapis.com/css2?family=JetBrains+Mono:wght@400;500;600&display=swap',
            'Lora' => 'https://fonts.googleapis.com/css2?family=Lora:wght@400;500;600;700&display=swap',
            'Playfair Display' => 'https://fonts.googleapis.com/css2?family=Playfair+Display:wght@400;500;600;700&display=swap',
            'Ubuntu' => 'https://fonts.googleapis.com/css2?family=Ubuntu:wght@400;500;700&display=swap',
            'Ubuntu Mono' => 'https://fonts.googleapis.com/css2?family=Ubuntu+Mono:wght@400;700&display=swap',
            'Plus Jakarta Sans' => 'https://fonts.googleapis.com/css2?family=Plus+Jakarta+Sans:wght@400;500;600;700&display=swap',
        ];

        $links = [];
        $fontString = implode(' ', $validFonts);

        foreach ($fontMap as $fontName => $url) {
            if (str_contains($fontString, $fontName)) {
                $links[] = $url;
            }
        }

        return $links;
    }

    public function buildThemeCSS(?string $themeId = null): ?string
    {
        $data = $this->loadThemeData($themeId);

        if ($data === null) {
            return null;
        }

        $variables = isset($data['variables']) && is_array($data['variables'])
            ? $this->sanitizeCssVariables($data['variables'])
            : [];
        $lightVariables = isset($data['light_variables']) && is_array($data['light_variables'])
            ? $this->sanitizeCssVariables($data['light_variables'])
            : [];
        $fonts = isset($data['fonts']) && is_array($data['fonts'])
            ? $data['fonts']
            : [];
        $radius = isset($data['radius']) && is_string($data['radius']) && $this->isValidCssLength($data['radius'])
            ? trim($data['radius'])
            : null;

        $parts = [];

        $darkLines = [];

        foreach ($variables as $key => $value) {
            $darkLines[] = "--{$key}: {$value};";
        }

        if ($radius !== null) {
            $darkLines[] = "--radius: {$radius};";
        }

        if ($darkLines !== []) {
            $parts[] = '.dark { '.implode(' ', $darkLines).' }';
        }

        if ($lightVariables !== []) {
            $lightLines = [];

            foreach ($lightVariables as $key => $value) {
                $lightLines[] = "--{$key}: {$value};";
            }

            if ($radius !== null) {
                $lightLines[] = "--radius: {$radius};";
            }

            $parts[] = ':root { '.implode(' ', $lightLines).' }';
        }

        $sans = isset($fonts['sans']) && is_string($fonts['sans'])
            ? $this->sanitizeCssFontFamily($fonts['sans'])
            : null;

        if ($sans !== null) {
            $parts[] = "body, button, input, select, textarea { font-family: {$sans}; }";
        }

        $heading = isset($fonts['heading']) && is_string($fonts['heading'])
            ? $this->sanitizeCssFontFamily($fonts['heading'])
            : null;

        if ($heading !== null) {
            $parts[] = "h1,h2,h3,h4,h5,h6 { font-family: {$heading}; }";
        }

        $mono = isset($fonts['mono']) && is_string($fonts['mono'])
            ? $this->sanitizeCssFontFamily($fonts['mono'])
            : null;

        if ($mono !== null) {
            $parts[] = "code,pre,kbd,.font-mono { font-family: {$mono} !important; }";
        }

        if ($parts === []) {
            return null;
        }

        return implode(' ', $parts);
    }

    protected function themesDirectory(): string
    {
        return $this->themesPath ?? storage_path('themes');
    }

    protected function resolveThemeFile(string $themeId): ?string
    {
        if (! $this->isValidThemeId($themeId)) {
            return null;
        }

        $themesDir = realpath($this->themesDirectory());

        if ($themesDir === false || ! is_dir($themesDir)) {
            return null;
        }

        $resolved = realpath($themesDir.DIRECTORY_SEPARATOR.$themeId.'.json');
        $prefix = rtrim($themesDir, DIRECTORY_SEPARATOR).DIRECTORY_SEPARATOR;

        if (
            $resolved === false
            || ! is_file($resolved)
            || ! str_starts_with($resolved, $prefix)
            || pathinfo($resolved, PATHINFO_FILENAME) !== $themeId
        ) {
            return null;
        }

        return $resolved;
    }

    /**
     * @return array<string, mixed>|null
     */
    protected function loadThemeData(?string $themeId = null): ?array
    {
        $themeId ??= $this->theme();
        $file = $this->resolveThemeFile($themeId);

        if ($file === null) {
            return null;
        }

        $contents = @file_get_contents($file);

        if ($contents === false) {
            return null;
        }

        $data = json_decode($contents, true);

        return is_array($data) ? $data : null;
    }

    /**
     * @param  array<mixed>  $variables
     * @return array<string, string>
     */
    protected function sanitizeCssVariables(array $variables): array
    {
        $sanitized = [];

        foreach ($variables as $key => $value) {
            if (! is_string($key) || ! is_string($value)) {
                continue;
            }

            $key = trim($key);
            $value = trim($value);

            if (preg_match('/\A[a-z0-9-]+\z/', $key) !== 1) {
                continue;
            }

            if (! $this->isValidCssVariableValue($value)) {
                continue;
            }

            $sanitized[$key] = $value;
        }

        return $sanitized;
    }

    protected function isValidCssVariableValue(string $value): bool
    {
        $value = trim($value);

        if ($value === '' || strlen($value) > 128) {
            return false;
        }

        if (preg_match('/\A#[0-9a-fA-F]{3,8}\z/', $value) === 1) {
            return true;
        }

        if (preg_match('/\A(?:rgb|rgba|hsl|hsla|oklch|oklab|lab|lch)\( *[0-9.%deg, \/+-]+ *\)\z/i', $value) === 1) {
            return true;
        }

        return preg_match('/\A(?:transparent|currentcolor|inherit|initial|unset|none|0|[0-9]+(?:\.[0-9]+)?(?:px|rem|em|%|vh|vw))\z/i', $value) === 1;
    }

    protected function isValidCssLength(string $value): bool
    {
        return preg_match('/\A(?:0|[0-9]+(?:\.[0-9]+)?(?:px|rem|em|%))\z/', trim($value)) === 1;
    }

    protected function sanitizeCssFontFamily(string $fontFamily): ?string
    {
        $tokens = explode(',', $fontFamily);
        $valid = [];

        foreach ($tokens as $token) {
            $token = trim($token);

            if ($token === '') {
                return null;
            }

            if (preg_match("/\A'[A-Za-z0-9 _-]+'\z/", $token) === 1 || preg_match('/\A-?[A-Za-z][A-Za-z0-9-]*\z/', $token) === 1) {
                $valid[] = $token;
            } else {
                return null;
            }
        }

        return $valid !== [] ? implode(', ', $valid) : null;
    }

    protected function normalizeAnnouncementIcon(?string $icon): string
    {
        return in_array($icon, self::announcementIcons(), true)
            ? $icon
            : 'megaphone';
    }
}
