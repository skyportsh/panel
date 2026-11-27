![Skyport Panel Logo](https://i.ibb.co/ksXNfYKD/The-next-step-for-Arc-Code-98.png)

![GitHub contributors](https://img.shields.io/github/contributors/skyportsh/panel?style=for-the-badge)
![GitHub forks](https://img.shields.io/github/forks/skyportsh/panel?style=for-the-badge)
![GitHub stars](https://img.shields.io/github/stars/skyportsh/panel?style=for-the-badge)
![GitHub issues](https://img.shields.io/github/issues/skyportsh/panel?style=for-the-badge)
![GitHub license](https://img.shields.io/github/license/skyportsh/panel?style=for-the-badge)
![GitHub last commit](https://img.shields.io/github/last-commit/skyportsh/panel?style=for-the-badge)

> [!IMPORTANT]  
> Skyport 1.0 is in development.

# Skyport Panel

Skyport is an game server panel built for the modern age. It's a drop in replacement for Pterodactyl, Pelican and others - with loads of nice new features plus an entirely rebuilt (from the ground up!) codebase.

It's easy to get started. One command to install the panel. One command to install the daemon. It can't get any easier than that.

- Documentation: [skyport.sh](https://skyport.sh)
- Support: [Join our Discord](https://discord.gg/PUuezaSqkY)

## Configuration

TODO

## Usage

TODO

## Updating

`scripts/skyport-panel.sh` updates a panel installed from Git. It needs `git`, `php`, `composer`
and `bun`.

From the panel directory, run it as the user who owns the panel files:

```bash
bash scripts/skyport-panel.sh update
```

If that user is not yours (for example `www-data`):

```bash
sudo -u www-data -H bash scripts/skyport-panel.sh update
```

To get a `skyport-panel` command available everywhere:

```bash
sudo bash scripts/skyport-panel.sh install-command
```

| Command | Effect |
| --- | --- |
| `skyport-panel update` | Back up, download, install dependencies, build, migrate and restart |
| `skyport-panel backup` | Back up the database and the `.env` file |
| `skyport-panel version` | Show the code version and `APP_VERSION` |

Add `--yes` to accept the default answers.

- The panel is in maintenance mode during the update.
- If server side rendering is used (a `bootstrap/ssr` folder or a `skyport-ssr` service), the
  SSR bundle is rebuilt too. The server restarts by itself when its service has `Restart=always`;
  otherwise the script shows the command to run. Set `SKYPORT_PANEL_SSR_SERVICE` if your service
  has another name.
- The update stops if panel files were modified locally.
- If it fails before the database migration, the previous version is restored. If it fails during
  or after the migration, the panel stays in maintenance mode and the backup location is shown.
- Backups are stored in `storage/app/private/update-backups` (SQLite, MySQL, MariaDB and
  PostgreSQL). They contain secrets, and old ones are not deleted automatically.
- Every node must run the `skyportd` version set in `APP_VERSION`. Update the nodes with
  `sudo skyport update <version>`.

This script is not meant for the Docker development setup.

## Contributing

Contributions are welcome! Fork the repo and open a pull request.
Bug reports and feature suggestions are also appreciated.

## License

(c) 2024-2026 Matt James, the Matt James Foundation (MJF) and contributors. All rights reserved. Licensed under the MIT License.