#!/usr/bin/env bash
#
# skyport-panel - update and back up a Skyport panel installed from Git.
#
# First run:    bash scripts/skyport-panel.sh update
# Optional:     sudo bash scripts/skyport-panel.sh install-command

set -Eeuo pipefail

CLI_PATH="${SKYPORT_PANEL_CLI_PATH:-/usr/local/bin/skyport-panel}"
SSR_SERVICE="${SKYPORT_PANEL_SSR_SERVICE:-skyport-ssr}"

PANEL_DIR=""
BACKUP_DIR=""
PREVIOUS_COMMIT=""
STAGE=""
WAS_DOWN=false
USES_SSR=false
ASSUME_YES=false

if [[ -t 1 ]]; then
    ORANGE=$'\033[38;2;240;90;36m'
    GREEN=$'\033[32m'
    RED=$'\033[31m'
    GRAY=$'\033[38;2;140;140;140m'
    BOLD=$'\033[1m'
    RESET=$'\033[0m'
else
    ORANGE="" GREEN="" RED="" GRAY="" BOLD="" RESET=""
fi

step() { printf '\n%s==>%s %s%s%s\n' "$ORANGE" "$RESET" "$BOLD" "$*" "$RESET"; }
info() { printf '%s•%s %s\n' "$GRAY" "$RESET" "$*"; }
ok() { printf '%s✓%s %s\n' "$GREEN" "$RESET" "$*"; }
warn() { printf '%s!%s %s\n' "$ORANGE" "$RESET" "$*" >&2; }
die() {
    printf '%s✗%s %s\n' "$RED" "$RESET" "$*" >&2
    exit 1
}

has() { command -v "$1" >/dev/null 2>&1; }

# confirm "Question" [y|n]
confirm() {
    local question="$1" default="${2:-y}" reply="" hint="[Y/n]"
    [[ "$default" == "n" ]] && hint="[y/N]"

    # --yes accepts the default answer of every question.
    if [[ "$ASSUME_YES" == true ]]; then
        [[ "$default" == "y" ]]
        return
    fi

    while true; do
        printf '%s›%s %s %s%s%s: ' "$ORANGE" "$RESET" "$question" "$GRAY" "$hint" "$RESET"
        IFS= read -r reply || die "Input closed. Run from an interactive terminal, or use --yes."
        case "${reply:-$default}" in
            [yY] | [yY][eE][sS]) return 0 ;;
            [nN] | [nN][oO]) return 1 ;;
            *) warn "Please answer y or n." ;;
        esac
    done
}

# ---------------------------------------------------------------------------
# Panel helpers
# ---------------------------------------------------------------------------

find_panel_dir() {
    local source="${BASH_SOURCE[0]}" target

    if [[ -n "${SKYPORT_PANEL_DIR:-}" ]]; then
        PANEL_DIR="$SKYPORT_PANEL_DIR"
    else
        # The installed command is a symbolic link to the script in the panel.
        while [[ -L "$source" ]]; do
            target="$(readlink "$source")"
            [[ "$target" == /* ]] || target="$(dirname "$source")/$target"
            source="$target"
        done
        PANEL_DIR="$(cd "$(dirname "$source")/.." && pwd)"
    fi

    [[ -f "$PANEL_DIR/artisan" && -f "$PANEL_DIR/composer.json" ]] \
        || die "No panel found in $PANEL_DIR. Set SKYPORT_PANEL_DIR to the panel directory."
    cd "$PANEL_DIR"
}

# Files written by another user would become unreadable for the web server.
check_user() {
    local owner
    owner="$(stat -c %U "$PANEL_DIR/artisan" 2>/dev/null || stat -f %Su "$PANEL_DIR/artisan")"

    if [[ "$(id -un)" != "$owner" ]]; then
        die "The panel belongs to '$owner'. Run: sudo -u $owner -H bash $PANEL_DIR/scripts/skyport-panel.sh $1"
    fi
}

require_tools() {
    local tool missing=""
    for tool in "$@"; do
        has "$tool" || missing="$missing $tool"
    done
    [[ -z "$missing" ]] || die "Missing required tools:$missing"
}

artisan() { php artisan "$@"; }

# panel_config KEY: reads a value from the Laravel configuration.
panel_config() {
    php -r '
        require "vendor/autoload.php";
        $app = require "bootstrap/app.php";
        $app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
        echo (string) config($argv[1]);
    ' "$1"
}

code_version() {
    sed -n 's/^[[:space:]]*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' composer.json | head -n 1
}

# ---------------------------------------------------------------------------
# Server side rendering (optional)
# ---------------------------------------------------------------------------

# SSR is in use when its bundle was built before or its service exists.
detect_ssr() {
    [[ -d bootstrap/ssr ]] || { has systemctl && systemctl cat "$SSR_SERVICE" >/dev/null 2>&1; }
}

build_interface() {
    if [[ "$USES_SSR" == true ]]; then
        # build:ssr builds both the browser assets and the SSR bundle.
        bun run build:ssr
    else
        bun run build
    fi
}

# The SSR process keeps the old bundle in memory until it is restarted. This
# script does not run as root, so it can only ask the process to exit and let
# systemd start it again.
restart_ssr() {
    [[ "$USES_SSR" == true ]] || return 0

    if has systemctl && systemctl is-active --quiet "$SSR_SERVICE" \
        && [[ "$(systemctl show -p Restart --value "$SSR_SERVICE" 2>/dev/null)" == "always" ]] \
        && artisan inertia:stop-ssr; then
        ok "SSR server restarting with the new bundle"
        return 0
    fi

    warn "Restart the SSR server so it loads the new bundle:"
    info "sudo systemctl restart $SSR_SERVICE"
}

# ---------------------------------------------------------------------------
# Backup
# ---------------------------------------------------------------------------

backup_database() {
    local connection host port database username password
    connection="$(panel_config database.default)"
    database="$(panel_config "database.connections.$connection.database")"
    host="$(panel_config "database.connections.$connection.host")"
    port="$(panel_config "database.connections.$connection.port")"
    username="$(panel_config "database.connections.$connection.username")"
    password="$(panel_config "database.connections.$connection.password")"

    case "$connection" in
        sqlite)
            [[ -f "$database" ]] || return 1
            # VACUUM INTO produces a consistent copy even while the panel writes.
            php -r '
                $pdo = new PDO("sqlite:" . $argv[1]);
                $pdo->setAttribute(PDO::ATTR_ERRMODE, PDO::ERRMODE_EXCEPTION);
                $pdo->exec("VACUUM INTO " . $pdo->quote($argv[2]));
            ' "$database" "$BACKUP_DIR/database.sqlite"
            ;;
        mysql | mariadb)
            local dump="mysqldump"
            has "$dump" || dump="mariadb-dump"
            has "$dump" || return 1
            MYSQL_PWD="$password" "$dump" --single-transaction --no-tablespaces \
                --host="$host" --port="$port" --user="$username" "$database" >"$BACKUP_DIR/database.sql"
            ;;
        pgsql)
            has pg_dump || return 1
            PGPASSWORD="$password" pg_dump --host="$host" --port="$port" --username="$username" \
                --file="$BACKUP_DIR/database.sql" "$database"
            ;;
        *)
            return 1
            ;;
    esac
}

create_backup() {
    step "Backing up"

    BACKUP_DIR="$PANEL_DIR/storage/app/private/update-backups/$(date +%Y%m%d-%H%M%S)-$$"
    (umask 077 && mkdir -p "$BACKUP_DIR")
    chmod 700 "$BACKUP_DIR"

    cp -p .env "$BACKUP_DIR/env"
    ok "Configuration (.env)"
    git rev-parse HEAD >"$BACKUP_DIR/commit"

    if (umask 077 && backup_database); then
        ok "Database"
    else
        warn "The database could not be backed up automatically."
        confirm "Continue without a database backup? (make your own first)" n \
            || die "Aborted. Nothing was changed."
    fi

    info "Backup saved in $BACKUP_DIR"
}

# ---------------------------------------------------------------------------
# Update
# ---------------------------------------------------------------------------

install_dependencies() {
    local environment
    environment="$(panel_config app.env)"

    if [[ "$environment" == "production" ]]; then
        composer install --no-dev --optimize-autoloader --no-interaction
    else
        composer install --no-interaction
    fi

    bun install --frozen-lockfile
}

reload_workers() {
    artisan queue:restart

    if artisan octane:status >/dev/null 2>&1; then
        artisan octane:reload
    fi
}

go_online() {
    if [[ "$WAS_DOWN" == true ]]; then
        info "The panel was already in maintenance mode and stays there."
    else
        artisan up
    fi
}

# Restores the previous code. Only safe while the database has not been touched.
roll_back() {
    step "Restoring the previous version"

    git reset --quiet --hard "$PREVIOUS_COMMIT" \
        && install_dependencies \
        && rm -rf public/build \
        && { [[ ! -d "$BACKUP_DIR/build" ]] || cp -Rp "$BACKUP_DIR/build" public/build; } \
        && { [[ ! -d "$BACKUP_DIR/ssr" ]] || { rm -rf bootstrap/ssr && cp -Rp "$BACKUP_DIR/ssr" bootstrap/ssr; }; } \
        && artisan optimize \
        && go_online
}

on_update_exit() {
    local status=$?
    trap - EXIT INT TERM
    set +e

    [[ $status -eq 0 ]] && return 0

    case "$STAGE" in
        code)
            warn "The update failed before the database was changed."
            if roll_back; then
                warn "The previous version is back in place."
            else
                warn "Restoring failed: the panel stays in maintenance mode."
                info "Previous commit: $PREVIOUS_COMMIT"
                info "Once fixed, run: php artisan up"
            fi
            ;;
        database)
            warn "The update failed while or after changing the database."
            warn "The panel stays in maintenance mode so no data gets damaged."
            info "Backup: $BACKUP_DIR"
            info "Previous commit: $PREVIOUS_COMMIT"
            info "Fix the error and run the update again, or restore the backup. Then: php artisan up"
            ;;
    esac

    exit "$status"
}

cmd_update() {
    check_user update
    require_tools git php composer bun
    [[ -f .env ]] || die "No .env file in $PANEL_DIR."
    git rev-parse --is-inside-work-tree >/dev/null 2>&1 || die "$PANEL_DIR is not a Git checkout."

    if [[ -n "$(git status --porcelain --untracked-files=no)" ]]; then
        git status --short --untracked-files=no >&2
        die "Some panel files were modified locally. Commit, stash or revert them first."
    fi

    local upstream incoming
    upstream="$(git rev-parse --abbrev-ref --symbolic-full-name '@{upstream}' 2>/dev/null)" \
        || die "The current branch does not track a remote branch. Check: git status"

    step "Looking for updates"
    git fetch --quiet
    git merge-base --is-ancestor HEAD "$upstream" \
        || die "Your branch has commits that are not on $upstream. Update it manually."

    incoming="$(git log --oneline "HEAD..$upstream")"
    if [[ -z "$incoming" ]]; then
        ok "The panel is already up to date."
        confirm "Reinstall dependencies and rebuild anyway?" n || return 0
    else
        printf '%s\n' "$incoming"
        confirm "Install these changes? The panel will be offline during the update." || return 0
    fi

    PREVIOUS_COMMIT="$(git rev-parse HEAD)"
    create_backup
    if [[ -d public/build ]]; then
        cp -Rp public/build "$BACKUP_DIR/build"
    fi
    if detect_ssr; then
        USES_SSR=true
    fi
    if [[ -d bootstrap/ssr ]]; then
        cp -Rp bootstrap/ssr "$BACKUP_DIR/ssr"
    fi

    if [[ -f storage/framework/down ]]; then
        WAS_DOWN=true
    fi

    trap on_update_exit EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM

    step "Entering maintenance mode"
    [[ "$WAS_DOWN" == true ]] || artisan down --retry=60
    STAGE="code"

    step "Downloading the new version"
    git merge --quiet --ff-only "$upstream"

    step "Installing dependencies"
    install_dependencies

    step "Building the interface"
    build_interface

    step "Updating the database"
    STAGE="database"
    artisan migrate --force

    step "Restarting"
    artisan optimize
    reload_workers
    restart_ssr
    go_online
    STAGE=""

    step "Done"
    ok "Panel updated to $(git rev-parse --short HEAD)"

    local configured shipped
    configured="$(panel_config app.version)"
    shipped="$(code_version)"
    info "APP_VERSION: $configured (skyportd nodes must run exactly this version)"
    if [[ -n "$shipped" && "$configured" != "$shipped" ]]; then
        warn "composer.json says $shipped. Check APP_VERSION in .env, then run: php artisan optimize"
    fi
    info "If you use PHP-FPM, reload it so it picks up the new code."
}

cmd_backup() {
    check_user backup
    require_tools git php
    [[ -f .env ]] || die "No .env file in $PANEL_DIR."
    create_backup
}

cmd_version() {
    require_tools git php
    printf 'Code:        %s (%s)\n' "$(code_version)" "$(git rev-parse --short HEAD)"
    printf 'APP_VERSION: %s\n' "$(panel_config app.version)"
}

cmd_install_command() {
    [[ "$(id -u)" -eq 0 || -w "$(dirname "$CLI_PATH")" ]] \
        || die "Run with sudo: sudo bash scripts/skyport-panel.sh install-command"
    [[ ! -e "$CLI_PATH" || -L "$CLI_PATH" ]] || die "$CLI_PATH already exists and is not a link."

    chmod +x "$PANEL_DIR/scripts/skyport-panel.sh"
    ln -sfn "$PANEL_DIR/scripts/skyport-panel.sh" "$CLI_PATH"
    ok "Command installed: $CLI_PATH"
}

cmd_help() {
    cat <<HELP
skyport-panel - manage a Skyport panel installed from Git

Usage: skyport-panel <command> [--yes]

  update             Back up, download the new version, build, migrate and restart
  backup             Back up the database and the .env file
  version            Show the installed version
  install-command    Add the 'skyport-panel' command (needs sudo)
  help               Show this help

--yes accepts the default answer of every question.
The panel directory is detected from the script, or set with SKYPORT_PANEL_DIR.
HELP
}

main() {
    local command="" argument

    for argument in "$@"; do
        case "$argument" in
            -y | --yes) ASSUME_YES=true ;;
            -h | --help) command="help" ;;
            -*) die "Unknown option: $argument" ;;
            *)
                [[ -z "$command" ]] || die "Unexpected argument: $argument"
                command="$argument"
                ;;
        esac
    done

    case "${command:-help}" in
        help) cmd_help ;;
        update | backup | version | install-command)
            find_panel_dir
            case "$command" in
                update) cmd_update ;;
                backup) cmd_backup ;;
                version) cmd_version ;;
                install-command) cmd_install_command ;;
            esac
            ;;
        *)
            cmd_help >&2
            die "Unknown command: $command"
            ;;
    esac
}

# Kept on one line: the update replaces this file while bash is still reading it.
main "$@"; exit
