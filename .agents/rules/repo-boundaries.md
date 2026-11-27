# Repo Boundaries

Strict separation between the Skyport `panel` application codebase and the `skyportsh/installer` repository.

## When this applies

- Adding or editing files under `scripts/` or root shell scripts.
- Editing installation, update, backup, or migration sections in `README.md`.
- Adding systemd units, Nginx configs, or deployment wrappers.

## Rules

- **CRITICAL**: NEVER add installation, update, backup, migration, or server management shell scripts (e.g., `scripts/skyport-panel.sh`) to `panel`.
- **CRITICAL**: All production installation, update, and migration scripts live exclusively in `https://github.com/skyportsh/installer` (`install-panel.sh`, `update-panel.sh`, `migrate-panel.sh`).
- **NEVER** create update scripts that skip `php artisan wayfinder:generate --with-form` or diverge from the official `/var/www/skyport` deployment layout.
- **ALWAYS** route installation, update, SSR restart, or backup improvements to `skyportsh/installer` instead of creating parallel scripts in `panel`.
- **ALWAYS** link to `https://github.com/skyportsh/installer` in `README.md` for installation, updates, and Pterodactyl migration.
