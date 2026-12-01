<?php

return [

    /*
    |--------------------------------------------------------------------------
    | Skyport Depot Source
    |--------------------------------------------------------------------------
    |
    | Reference URL for the upstream depot repository this catalog mirrors.
    | The Docker image tags below come from the same namespace.
    |
    */

    'source_url' => 'https://github.com/skyportsh/depot',

    /*
    |--------------------------------------------------------------------------
    | Categories
    |--------------------------------------------------------------------------
    */

    'categories' => [
        [
            'key' => 'minecraft',
            'label' => 'Minecraft',
            'description' => 'Vanilla, modded and proxy Java Minecraft servers.',
        ],
        [
            'key' => 'game',
            'label' => 'Games',
            'description' => 'Dedicated game servers running on the depot images.',
        ],
        [
            'key' => 'runtime',
            'label' => 'Runtimes',
            'description' => 'Generic language runtimes for custom workloads.',
        ],
    ],

    /*
    |--------------------------------------------------------------------------
    | Catalog Entries
    |--------------------------------------------------------------------------
    |
    | Each entry compiles into a Skyport Cargo with the matching slug. The
    | install scripts run inside the listed installer container, which is
    | itself a depot image (ghcr.io/skyportsh/installers:debian).
    |
    */

    'items' => [

        // ─── Minecraft ─────────────────────────────────────────────────────

        [
            'key' => 'minecraft-vanilla',
            'category' => 'minecraft',
            'icon' => 'cube',
            'name' => 'Minecraft: Vanilla',
            'author' => 'skyport',
            'description' => 'Official Mojang Minecraft Java server. Latest release by default; pick any version.',
            'startup' => 'java -Xms128M -Xmx{{SERVER_MEMORY}}M -Dterminal.jline=false -Dterminal.ansi=true -jar {{SERVER_JARFILE}}',
            'docker_images' => [
                'Java 25' => 'ghcr.io/skyportsh/images:java_25',
                'Java 21' => 'ghcr.io/skyportsh/images:java_21',
                'Java 17' => 'ghcr.io/skyportsh/images:java_17',
            ],
            'features' => ['eula'],
            'config_files' => '{"server.properties":{"parser":"properties","find":{"server-ip":"0.0.0.0","server-port":"{{server.build.default.port}}","query.port":"{{server.build.default.port}}"}}}',
            'config_startup' => '{"done":")! For help, type"}',
            'config_logs' => '{}',
            'config_stop' => 'stop',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -eo pipefail

apt update
apt install -y curl jq

cd /mnt/server

if [ -z "${MINECRAFT_VERSION}" ] || [ "${MINECRAFT_VERSION}" == "latest" ]; then
    MINECRAFT_VERSION=$(curl -fsSL https://launchermeta.mojang.com/mc/game/version_manifest.json | jq -r '.latest.release')
fi

MANIFEST_URL=$(curl -fsSL https://launchermeta.mojang.com/mc/game/version_manifest.json | jq -r --arg V "${MINECRAFT_VERSION}" '.versions[] | select(.id==$V) | .url')

if [ -z "${MANIFEST_URL}" ] || [ "${MANIFEST_URL}" == "null" ]; then
    echo "Could not resolve Minecraft version ${MINECRAFT_VERSION}."
    exit 1
fi

VERSION_JSON=$(curl -fsSL "${MANIFEST_URL}")
DOWNLOAD_URL=$(echo "${VERSION_JSON}" | jq -r '.downloads.server.url // empty')
EXPECTED_SHA1=$(echo "${VERSION_JSON}" | jq -r '.downloads.server.sha1 // empty')

if [[ ! "${DOWNLOAD_URL}" =~ ^https:// ]] || [[ ! "${EXPECTED_SHA1}" =~ ^[0-9a-f]{40}$ ]]; then
    echo "Minecraft ${MINECRAFT_VERSION} has no verifiable server download."
    exit 1
fi

curl -fsSL -o "${SERVER_JARFILE}" "${DOWNLOAD_URL}"

# Mojang publishes the server jar's SHA-1 in the version manifest
# (launchermeta), separately from the jar host (piston-data).
if ! echo "${EXPECTED_SHA1}  ${SERVER_JARFILE}" | sha1sum -c -; then
    echo "Checksum mismatch for the Minecraft server jar; aborting."
    rm -f "${SERVER_JARFILE}"
    exit 1
fi

echo "eula=true" > eula.txt
BASH,
            'variables' => [
                [
                    'name' => 'Server Jar File',
                    'description' => 'Filename the server jar is saved to.',
                    'env_variable' => 'SERVER_JARFILE',
                    'default_value' => 'server.jar',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^([\w\d._-]+)(\.jar)$/',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Minecraft Version',
                    'description' => 'Vanilla version to install. Use "latest" for the newest release.',
                    'env_variable' => 'MINECRAFT_VERSION',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:32',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'minecraft-paper',
            'category' => 'minecraft',
            'icon' => 'leaf',
            'name' => 'Minecraft: Paper',
            'author' => 'skyport',
            'description' => 'High-performance Spigot fork with plugin support and aggressive optimisations.',
            'startup' => 'java -Xms128M -Xmx{{SERVER_MEMORY}}M -Dterminal.jline=false -Dterminal.ansi=true -jar {{SERVER_JARFILE}}',
            'docker_images' => [
                'Java 25' => 'ghcr.io/skyportsh/images:java_25',
                'Java 21' => 'ghcr.io/skyportsh/images:java_21',
                'Java 17' => 'ghcr.io/skyportsh/images:java_17',
            ],
            'features' => ['eula'],
            'config_files' => '{"server.properties":{"parser":"properties","find":{"server-ip":"0.0.0.0","server-port":"{{server.build.default.port}}","query.port":"{{server.build.default.port}}"}}}',
            'config_startup' => '{"done":")! For help, type"}',
            'config_logs' => '{}',
            'config_stop' => 'stop',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -eo pipefail

apt update
apt install -y curl jq

cd /mnt/server

API="https://fill.papermc.io/v3/projects/paper"

if [ -z "${MINECRAFT_VERSION}" ] || [ "${MINECRAFT_VERSION}" == "latest" ]; then
    # Newest stable version (skip release candidates and pre-releases).
    MINECRAFT_VERSION=$(curl -fsSL "${API}" | jq -r '[.versions[][] | select(test("-(rc|pre|snapshot)") | not)] | .[0]')
fi

if [ -z "${BUILD_NUMBER}" ] || [ "${BUILD_NUMBER}" == "latest" ]; then
    # Newest stable build of that version.
    BUILD_JSON=$(curl -fsSL "${API}/versions/${MINECRAFT_VERSION}/builds" | jq -c '[.[] | select(.channel == "STABLE")] | .[0]')
else
    BUILD_JSON=$(curl -fsSL "${API}/versions/${MINECRAFT_VERSION}/builds/${BUILD_NUMBER}")
fi

DOWNLOAD_URL=$(echo "${BUILD_JSON}" | jq -r '.downloads["server:default"].url')
EXPECTED_SHA256=$(echo "${BUILD_JSON}" | jq -r '.downloads["server:default"].checksums.sha256')

if [ -z "${DOWNLOAD_URL}" ] || [ "${DOWNLOAD_URL}" == "null" ]; then
    echo "Could not resolve a Paper download for version ${MINECRAFT_VERSION} (build ${BUILD_NUMBER:-latest})."
    exit 1
fi

curl -fsSL -o "${SERVER_JARFILE}" "${DOWNLOAD_URL}"

if ! echo "${EXPECTED_SHA256}  ${SERVER_JARFILE}" | sha256sum -c -; then
    echo "Checksum mismatch for the downloaded Paper jar."
    rm -f "${SERVER_JARFILE}"
    exit 1
fi

echo "eula=true" > eula.txt
BASH,
            'variables' => [
                [
                    'name' => 'Server Jar File',
                    'description' => 'Filename the Paper jar is saved to.',
                    'env_variable' => 'SERVER_JARFILE',
                    'default_value' => 'server.jar',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^([\w\d._-]+)(\.jar)$/',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Minecraft Version',
                    'description' => 'Paper Minecraft version. Use "latest" for the newest available.',
                    'env_variable' => 'MINECRAFT_VERSION',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:32',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Build Number',
                    'description' => 'Specific Paper build number, or "latest".',
                    'env_variable' => 'BUILD_NUMBER',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:32',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'minecraft-forge',
            'category' => 'minecraft',
            'icon' => 'hammer',
            'name' => 'Minecraft: Forge',
            'author' => 'skyport',
            'description' => 'Forge mod-loader server. Drop mods into /mods after install.',
            'startup' => 'java -Xms128M -Xmx{{SERVER_MEMORY}}M -Dterminal.jline=false -Dterminal.ansi=true @user_jvm_args.txt @libraries/net/minecraftforge/forge/{{MINECRAFT_VERSION}}-{{FORGE_VERSION}}/unix_args.txt nogui',
            'docker_images' => [
                'Java 21' => 'ghcr.io/skyportsh/images:java_21',
                'Java 17' => 'ghcr.io/skyportsh/images:java_17',
            ],
            'features' => ['eula'],
            'config_files' => '{"server.properties":{"parser":"properties","find":{"server-ip":"0.0.0.0","server-port":"{{server.build.default.port}}","query.port":"{{server.build.default.port}}"}}}',
            'config_startup' => '{"done":")! For help, type"}',
            'config_logs' => '{}',
            'config_stop' => 'stop',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -eo pipefail

apt update
apt install -y curl jq openjdk-21-jre-headless

cd /mnt/server

INSTALLER_URL="https://maven.minecraftforge.net/net/minecraftforge/forge/${MINECRAFT_VERSION}-${FORGE_VERSION}/forge-${MINECRAFT_VERSION}-${FORGE_VERSION}-installer.jar"
curl -fsSL -o forge-installer.jar "${INSTALLER_URL}"

# Forge publishes no hash outside its Maven, so verify against the Maven
# .sha1 sidecar; this catches corrupted or swapped downloads but not a
# compromise of maven.minecraftforge.net itself.
EXPECTED_SHA1=$(curl -fsSL "${INSTALLER_URL}.sha1" | tr -d '[:space:]')

if [[ ! "${EXPECTED_SHA1}" =~ ^[0-9a-f]{40}$ ]] || ! echo "${EXPECTED_SHA1}  forge-installer.jar" | sha1sum -c -; then
    echo "Checksum verification failed for the Forge installer; aborting."
    rm -f forge-installer.jar
    exit 1
fi

java -jar forge-installer.jar --installServer
rm -f forge-installer.jar forge-installer.jar.log
echo "eula=true" > eula.txt
BASH,
            'variables' => [
                [
                    'name' => 'Minecraft Version',
                    'description' => 'Minecraft base version (e.g. 1.20.1).',
                    'env_variable' => 'MINECRAFT_VERSION',
                    'default_value' => '1.20.1',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:32',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Forge Version',
                    'description' => 'Forge build for the selected Minecraft version (e.g. 47.2.20).',
                    'env_variable' => 'FORGE_VERSION',
                    'default_value' => '47.2.20',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:32',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'minecraft-fabric',
            'category' => 'minecraft',
            'icon' => 'puzzle',
            'name' => 'Minecraft: Fabric',
            'author' => 'skyport',
            'description' => 'Lightweight Fabric mod-loader server. Drop mods into /mods after install.',
            'startup' => 'java -Xms128M -Xmx{{SERVER_MEMORY}}M -Dterminal.jline=false -Dterminal.ansi=true -jar {{SERVER_JARFILE}} nogui',
            'docker_images' => [
                'Java 25' => 'ghcr.io/skyportsh/images:java_25',
                'Java 21' => 'ghcr.io/skyportsh/images:java_21',
                'Java 17' => 'ghcr.io/skyportsh/images:java_17',
            ],
            'features' => ['eula'],
            'config_files' => '{"server.properties":{"parser":"properties","find":{"server-ip":"0.0.0.0","server-port":"{{server.build.default.port}}","query.port":"{{server.build.default.port}}"}}}',
            'config_startup' => '{"done":")! For help, type"}',
            'config_logs' => '{}',
            'config_stop' => 'stop',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -euo pipefail

apt update
apt install -y curl jq

cd /mnt/server

API="https://meta.fabricmc.net/v2/versions"
MINECRAFT_VERSION="${MINECRAFT_VERSION:-latest}"
LOADER_VERSION="${LOADER_VERSION:-latest}"

# Newest stable entry of a Fabric meta listing.
latest_stable() {
    curl -fsSL "${API}/$1" | jq -r 'map(select(.stable))[0].version'
}

if [ "${MINECRAFT_VERSION}" == "latest" ]; then
    MINECRAFT_VERSION=$(latest_stable game)
fi

if [ "${LOADER_VERSION}" == "latest" ]; then
    LOADER_VERSION=$(latest_stable loader)
fi

INSTALLER_VERSION=$(latest_stable installer)

echo "Installing Fabric ${LOADER_VERSION} for Minecraft ${MINECRAFT_VERSION}."
# The Fabric server launcher is generated on demand by meta.fabricmc.net and
# has no published checksum, so it can only be fetched over HTTPS with --fail.
# The launcher verifies the Mojang server jar it downloads on first start.
curl -fsSL -o "${SERVER_JARFILE}" "${API}/loader/${MINECRAFT_VERSION}/${LOADER_VERSION}/${INSTALLER_VERSION}/server/jar"

mkdir -p mods
echo "eula=true" > eula.txt
BASH,
            'variables' => [
                [
                    'name' => 'Server Jar File',
                    'description' => 'Filename the Fabric jar is saved to.',
                    'env_variable' => 'SERVER_JARFILE',
                    'default_value' => 'server.jar',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^([\w\d._-]+)(\.jar)$/',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Minecraft Version',
                    'description' => 'Minecraft version. Use "latest" for the newest release.',
                    'env_variable' => 'MINECRAFT_VERSION',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^[\w.+-]+$/|max:32',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Loader Version',
                    'description' => 'Fabric loader version, or "latest".',
                    'env_variable' => 'LOADER_VERSION',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^[\w.+-]+$/|max:32',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'minecraft-neoforge',
            'category' => 'minecraft',
            'icon' => 'hammer',
            'name' => 'Minecraft: NeoForge',
            'author' => 'skyport',
            'description' => 'NeoForge mod-loader server for Minecraft 1.20.2 and newer. Drop mods into /mods after install.',
            'startup' => 'java -Xms128M -Xmx{{SERVER_MEMORY}}M -Dterminal.jline=false -Dterminal.ansi=true @user_jvm_args.txt @unix_args.txt nogui',
            'docker_images' => [
                'Java 25' => 'ghcr.io/skyportsh/images:java_25',
                'Java 21' => 'ghcr.io/skyportsh/images:java_21',
                'Java 17' => 'ghcr.io/skyportsh/images:java_17',
            ],
            'features' => ['eula'],
            'config_files' => '{"server.properties":{"parser":"properties","find":{"server-ip":"0.0.0.0","server-port":"{{server.build.default.port}}","query.port":"{{server.build.default.port}}"}}}',
            'config_startup' => '{"done":")! For help, type"}',
            'config_logs' => '{}',
            'config_stop' => 'stop',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -euo pipefail

apt update
apt install -y curl jq tar

cd /mnt/server

MAVEN="https://maven.neoforged.net"
MINECRAFT_VERSION="${MINECRAFT_VERSION:-latest}"
NEOFORGE_VERSION="${NEOFORGE_VERSION:-latest}"

if [ "${NEOFORGE_VERSION}" == "latest" ]; then
    # NeoForge versions start with the Minecraft version they target:
    # 1.21.1 -> 21.1.x, 1.21 -> 21.0.x, 26.3 -> 26.3.0.x, 26.1.2 -> 26.1.2.x.
    PREFIX=""

    if [ "${MINECRAFT_VERSION}" != "latest" ]; then
        IFS=. read -r MAJOR MINOR PATCH <<< "${MINECRAFT_VERSION}"

        if [ "${MAJOR}" == "1" ]; then
            PREFIX="${MINOR}.${PATCH:-0}."
        else
            PREFIX="${MAJOR}.${MINOR}.${PATCH:-0}."
        fi
    fi

    VERSIONS=$(curl -fsSL "${MAVEN}/api/maven/versions/releases/net/neoforged/neoforge" \
        | jq -r --arg prefix "${PREFIX}" '.versions[] | select(startswith($prefix) and (startswith("0.") | not))')

    # Newest release, or the newest beta when that version has no release yet.
    NEOFORGE_VERSION=$(echo "${VERSIONS}" | grep -E '^[0-9.]+$' | sort -V | tail -n 1 || true)

    if [ -z "${NEOFORGE_VERSION}" ]; then
        NEOFORGE_VERSION=$(echo "${VERSIONS}" | grep -E '^[0-9.]+-beta$' | sort -V | tail -n 1 || true)
    fi
fi

if [ -z "${NEOFORGE_VERSION}" ]; then
    echo "No NeoForge release found for Minecraft ${MINECRAFT_VERSION}."
    exit 1
fi

# The installer runs on a temporary JRE matching the newest Minecraft requirement.
case "$(uname -m)" in
    x86_64) JAVA_ARCH="x64" ;;
    aarch64 | arm64) JAVA_ARCH="aarch64" ;;
    *) echo "Unsupported architecture: $(uname -m)"; exit 1 ;;
esac

# Adoptium's API publishes the JRE archive's SHA-256 separately from the
# GitHub release asset that hosts it.
JRE_ASSET=$(curl -fsSL "https://api.adoptium.net/v3/assets/latest/25/hotspot?architecture=${JAVA_ARCH}&image_type=jre&os=linux&vendor=eclipse")
JRE_URL=$(echo "${JRE_ASSET}" | jq -r '.[0].binary.package.link // empty')
JRE_SHA256=$(echo "${JRE_ASSET}" | jq -r '.[0].binary.package.checksum // empty')

if [[ ! "${JRE_URL}" =~ ^https:// ]] || [[ ! "${JRE_SHA256}" =~ ^[0-9a-f]{64}$ ]]; then
    echo "Could not resolve a verifiable Java runtime download."
    exit 1
fi

curl -fsSL -o /tmp/jre.tar.gz "${JRE_URL}"

if ! echo "${JRE_SHA256}  /tmp/jre.tar.gz" | sha256sum -c -; then
    echo "Checksum mismatch for the Java runtime; aborting."
    exit 1
fi

mkdir -p /tmp/jre
tar -xzf /tmp/jre.tar.gz -C /tmp/jre --strip-components=1
rm -f /tmp/jre.tar.gz

echo "Installing NeoForge ${NEOFORGE_VERSION}."
INSTALLER_URL="${MAVEN}/releases/net/neoforged/neoforge/${NEOFORGE_VERSION}/neoforge-${NEOFORGE_VERSION}-installer.jar"
curl -fsSL -o neoforge-installer.jar "${INSTALLER_URL}"

# NeoForge only publishes hashes as Maven sidecars on the same host, so this
# guards against corrupted or swapped downloads, not a compromised Maven.
EXPECTED_SHA256=$(curl -fsSL "${INSTALLER_URL}.sha256" | tr -d '[:space:]')

if [[ ! "${EXPECTED_SHA256}" =~ ^[0-9a-f]{64}$ ]] || ! echo "${EXPECTED_SHA256}  neoforge-installer.jar" | sha256sum -c -; then
    echo "Checksum verification failed for the NeoForge installer; aborting."
    rm -f neoforge-installer.jar
    exit 1
fi

/tmp/jre/bin/java -jar neoforge-installer.jar --install-server .

# A fixed path keeps the startup command independent from the installed version.
cp "libraries/net/neoforged/neoforge/${NEOFORGE_VERSION}/unix_args.txt" unix_args.txt
rm -f neoforge-installer.jar neoforge-installer.jar.log run.sh run.bat

touch user_jvm_args.txt
mkdir -p mods
echo "eula=true" > eula.txt
BASH,
            'variables' => [
                [
                    'name' => 'Minecraft Version',
                    'description' => 'Minecraft version (e.g. 1.21.1 or 26.3). Ignored when a NeoForge version is set.',
                    'env_variable' => 'MINECRAFT_VERSION',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^[\w.+-]+$/|max:32',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'NeoForge Version',
                    'description' => 'Exact NeoForge version (e.g. 21.1.200), or "latest".',
                    'env_variable' => 'NEOFORGE_VERSION',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^[\w.+-]+$/|max:32',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'minecraft-velocity',
            'category' => 'minecraft',
            'icon' => 'network',
            'name' => 'Minecraft: Velocity',
            'author' => 'skyport',
            'description' => 'Modern, high-performance Minecraft proxy from PaperMC. Configure backends in velocity.toml.',
            'startup' => 'java -Xms128M -Xmx{{SERVER_MEMORY}}M -XX:+UseG1GC -XX:G1HeapRegionSize=4M -XX:+UnlockExperimentalVMOptions -XX:+ParallelRefProcEnabled -XX:MaxInlineLevel=15 -Dterminal.jline=false -Dterminal.ansi=true -jar {{SERVER_JARFILE}} --port {{SERVER_PORT}}',
            'docker_images' => [
                'Java 25' => 'ghcr.io/skyportsh/images:java_25',
                'Java 21' => 'ghcr.io/skyportsh/images:java_21',
                'Java 17' => 'ghcr.io/skyportsh/images:java_17',
            ],
            'features' => [],
            'config_files' => '{}',
            'config_startup' => '{"done":"Done ("}',
            'config_logs' => '{}',
            'config_stop' => 'shutdown',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -euo pipefail

apt update
apt install -y curl jq

cd /mnt/server

API="https://fill.papermc.io/v3/projects/velocity"
VELOCITY_VERSION="${VELOCITY_VERSION:-latest}"
BUILD_NUMBER="${BUILD_NUMBER:-latest}"

if [ "${VELOCITY_VERSION}" == "latest" ]; then
    # Newest version that is not a snapshot.
    VELOCITY_VERSION=$(curl -fsSL "${API}" | jq -r '[.versions[][] | select(test("SNAPSHOT") | not)] | .[0]')
fi

if [ "${BUILD_NUMBER}" == "latest" ]; then
    # Newest stable build, or the newest build for versions without one.
    BUILD_JSON=$(curl -fsSL "${API}/versions/${VELOCITY_VERSION}/builds" | jq -c 'map(select(.channel == "STABLE"))[0] // .[0]')
else
    BUILD_JSON=$(curl -fsSL "${API}/versions/${VELOCITY_VERSION}/builds/${BUILD_NUMBER}")
fi

DOWNLOAD_URL=$(echo "${BUILD_JSON}" | jq -r '.downloads["server:default"].url // empty')
EXPECTED_SHA256=$(echo "${BUILD_JSON}" | jq -r '.downloads["server:default"].checksums.sha256 // empty')

if [ -z "${DOWNLOAD_URL}" ]; then
    echo "Could not resolve a Velocity download for version ${VELOCITY_VERSION} (build ${BUILD_NUMBER})."
    exit 1
fi

echo "Installing Velocity ${VELOCITY_VERSION}."
curl -fsSL -o "${SERVER_JARFILE}" "${DOWNLOAD_URL}"
echo "${EXPECTED_SHA256}  ${SERVER_JARFILE}" | sha256sum -c -
BASH,
            'variables' => [
                [
                    'name' => 'Server Jar File',
                    'description' => 'Filename the Velocity jar is saved to.',
                    'env_variable' => 'SERVER_JARFILE',
                    'default_value' => 'velocity.jar',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^([\w\d._-]+)(\.jar)$/',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Velocity Version',
                    'description' => 'Velocity version, or "latest". Velocity 4 requires Java 25.',
                    'env_variable' => 'VELOCITY_VERSION',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^[\w.+-]+$/|max:32',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Build Number',
                    'description' => 'Specific Velocity build number, or "latest".',
                    'env_variable' => 'BUILD_NUMBER',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^[\w.+-]+$/|max:32',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'minecraft-bungeecord',
            'category' => 'minecraft',
            'icon' => 'network',
            'name' => 'Minecraft: BungeeCord',
            'author' => 'skyport',
            'description' => 'Classic SpigotMC proxy linking several Minecraft servers. Configure backends in config.yml.',
            'startup' => 'java -Xms128M -Xmx{{SERVER_MEMORY}}M -Dterminal.jline=false -Dterminal.ansi=true -jar {{SERVER_JARFILE}}',
            'docker_images' => [
                'Java 25' => 'ghcr.io/skyportsh/images:java_25',
                'Java 21' => 'ghcr.io/skyportsh/images:java_21',
                'Java 17' => 'ghcr.io/skyportsh/images:java_17',
            ],
            'features' => [],
            'config_files' => '{"config.yml":{"parser":"file","find":{"host:":"host: 0.0.0.0:{{server.build.default.port}}","query_port:":"query_port: {{server.build.default.port}}"}}}',
            'config_startup' => '{"done":"Listening on "}',
            'config_logs' => '{}',
            'config_stop' => 'end',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -euo pipefail

apt update
apt install -y curl

cd /mnt/server

BUNGEE_BUILD="${BUNGEE_BUILD:-latest}"

if [ "${BUNGEE_BUILD}" == "latest" ]; then
    BUNGEE_BUILD="lastStableBuild"
fi

echo "Installing BungeeCord (${BUNGEE_BUILD})."
# BungeeCord is only distributed as a Jenkins artifact and its CI API is not
# reachable for automated fingerprint lookups, so there is no upstream hash to
# verify; the jar is fetched over HTTPS with --fail only.
curl -fsSL -o "${SERVER_JARFILE}" "https://ci.md-5.net/job/BungeeCord/${BUNGEE_BUILD}/artifact/bootstrap/target/BungeeCord.jar"

# Seed the listener so the panel can bind it to the allocated port on boot.
# BungeeCord fills in every other setting on its first start.
if [ ! -f config.yml ]; then
    cat > config.yml <<'YAML'
listeners:
- host: 0.0.0.0:25577
  query_port: 25577
YAML
fi
BASH,
            'variables' => [
                [
                    'name' => 'Server Jar File',
                    'description' => 'Filename the BungeeCord jar is saved to.',
                    'env_variable' => 'SERVER_JARFILE',
                    'default_value' => 'bungeecord.jar',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^([\w\d._-]+)(\.jar)$/',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'BungeeCord Build',
                    'description' => 'Jenkins build number, or "latest" for the last stable build.',
                    'env_variable' => 'BUNGEE_BUILD',
                    'default_value' => 'latest',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|regex:/^(latest|\d+)$/',
                    'field_type' => 'text',
                ],
            ],
        ],

        // ─── Games ─────────────────────────────────────────────────────────

        [
            'key' => 'game-rust',
            'category' => 'game',
            'icon' => 'flame',
            'name' => 'Rust',
            'author' => 'skyport',
            'description' => 'Facepunch Rust dedicated server, installed via SteamCMD.',
            'startup' => './RustDedicated -batchmode +server.port {{SERVER_PORT}} +server.identity "rust" +rcon.port {{RCON_PORT}} +rcon.web true +server.hostname "{{HOSTNAME}}" +server.level "{{LEVEL}}" +server.description "{{DESCRIPTION}}" +server.url "{{SERVER_URL}}" +server.headerimage "{{SERVER_IMG}}" +server.maxplayers {{MAX_PLAYERS}} +rcon.password "{{RCON_PASS}}" +server.saveinterval {{SAVEINTERVAL}} +app.port {{APP_PORT}}',
            'docker_images' => [
                'Rust' => 'ghcr.io/skyportsh/games:rust',
            ],
            'features' => [],
            'config_files' => '{}',
            'config_startup' => '{"done":"Server startup complete"}',
            'config_logs' => '{}',
            'config_stop' => 'quit',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -eo pipefail

apt update
apt install -y curl tar lib32gcc-s1

mkdir -p /mnt/server/steamcmd
cd /mnt/server/steamcmd
# The SteamCMD bootstrap archive has no published checksum from Valve; it is fetched
# over HTTPS with --fail, and SteamCMD then validates the game files it installs.
curl -fsSL https://steamcdn-a.akamaihd.net/client/installer/steamcmd_linux.tar.gz | tar -xz

# SteamCMD often fails on its first run while self-updating or before appinfo is cached, so prime and retry.
./steamcmd.sh +quit || true
for attempt in 1 2 3; do
    if ./steamcmd.sh +@sSteamCmdForcePlatformType linux +force_install_dir /mnt/server +login anonymous +app_info_update 1 +app_update 258550 validate +quit; then
        exit 0
    fi
    echo "SteamCMD attempt ${attempt} failed."
    sleep 3
done
exit 1
BASH,
            'variables' => [
                [
                    'name' => 'Hostname',
                    'description' => 'Server name shown in the in-game browser.',
                    'env_variable' => 'HOSTNAME',
                    'default_value' => 'A Skyport Rust Server',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:64',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Level',
                    'description' => 'Map procedural generation seed/level.',
                    'env_variable' => 'LEVEL',
                    'default_value' => 'Procedural Map',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:64',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Max Players',
                    'description' => 'Maximum players allowed online at once.',
                    'env_variable' => 'MAX_PLAYERS',
                    'default_value' => '40',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|integer|min:1|max:512',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'RCON Password',
                    'description' => 'Password for RCON access.',
                    'env_variable' => 'RCON_PASS',
                    'default_value' => 'CHANGEME',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|min:6|max:64',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'RCON Port',
                    'description' => 'Port the RCON listener binds to.',
                    'env_variable' => 'RCON_PORT',
                    'default_value' => '28016',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|integer|min:1024|max:65535',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'App Port',
                    'description' => 'Rust+ companion app port.',
                    'env_variable' => 'APP_PORT',
                    'default_value' => '28082',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|integer|min:1024|max:65535',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Save Interval',
                    'description' => 'Seconds between automatic world saves.',
                    'env_variable' => 'SAVEINTERVAL',
                    'default_value' => '300',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|integer|min:60|max:3600',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Description',
                    'description' => 'Long-form description displayed in the server browser.',
                    'env_variable' => 'DESCRIPTION',
                    'default_value' => 'Powered by Skyport',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'nullable|string|max:255',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Server URL',
                    'description' => 'Optional homepage URL.',
                    'env_variable' => 'SERVER_URL',
                    'default_value' => 'https://skyport.dev',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'nullable|url|max:255',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Header Image',
                    'description' => 'URL to a 512x256 PNG header image.',
                    'env_variable' => 'SERVER_IMG',
                    'default_value' => '',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'nullable|url|max:255',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'game-garrysmod',
            'category' => 'game',
            'icon' => 'puzzle',
            'name' => "Garry's Mod",
            'author' => 'skyport',
            'description' => 'Source-engine sandbox. Installs the Garry\'s Mod dedicated server (app 4020) via SteamCMD.',
            'startup' => './srcds_run -game garrysmod -console -port {{SERVER_PORT}} +map {{SRCDS_MAP}} +maxplayers {{MAX_PLAYERS}} +gamemode {{GAMEMODE}} $( [ -z "{{WORKSHOP_ID}}" ] || printf %s "+host_workshop_collection {{WORKSHOP_ID}}" ) $( [ "{{LUA_REFRESH}}" == "1" ] || printf %s "-disableluarefresh" )',
            'docker_images' => [
                'Source' => 'ghcr.io/skyportsh/games:source',
            ],
            'features' => [],
            'config_files' => '{}',
            'config_startup' => '{"done":"VAC secure mode is activated"}',
            'config_logs' => '{}',
            'config_stop' => 'quit',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -eo pipefail

apt update
apt install -y curl tar lib32gcc-s1 lib32stdc++6

mkdir -p /mnt/server/steamcmd
cd /mnt/server/steamcmd
# The SteamCMD bootstrap archive has no published checksum from Valve; it is fetched
# over HTTPS with --fail, and SteamCMD then validates the game files it installs.
curl -fsSL https://steamcdn-a.akamaihd.net/client/installer/steamcmd_linux.tar.gz | tar -xz

# SteamCMD often fails on its first run while self-updating or before appinfo is cached, so prime and retry.
./steamcmd.sh +quit || true
for attempt in 1 2 3; do
    if ./steamcmd.sh +@sSteamCmdForcePlatformType linux +force_install_dir /mnt/server +login anonymous +app_info_update 1 +app_update 4020 validate +quit; then
        exit 0
    fi
    echo "SteamCMD attempt ${attempt} failed."
    sleep 3
done
exit 1
BASH,
            'variables' => [
                [
                    'name' => 'Map',
                    'description' => 'Initial map to load.',
                    'env_variable' => 'SRCDS_MAP',
                    'default_value' => 'gm_construct',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:64',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Max Players',
                    'description' => 'Maximum number of players.',
                    'env_variable' => 'MAX_PLAYERS',
                    'default_value' => '32',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|integer|min:1|max:128',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Gamemode',
                    'description' => 'Initial gamemode (sandbox, ttt, darkrp, …).',
                    'env_variable' => 'GAMEMODE',
                    'default_value' => 'sandbox',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:32',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Workshop Collection ID',
                    'description' => 'Optional Steam Workshop collection ID to download and mount on startup.',
                    'env_variable' => 'WORKSHOP_ID',
                    'default_value' => '',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'nullable|regex:/^\d+$/|max:32',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Lua Auto-Refresh',
                    'description' => 'Automatically reload modified Lua files on disk (1 = enabled, 0 = disabled).',
                    'env_variable' => 'LUA_REFRESH',
                    'default_value' => '1',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|in:0,1',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'game-tf2',
            'category' => 'game',
            'icon' => 'crosshair',
            'name' => 'Team Fortress 2',
            'author' => 'skyport',
            'description' => 'Team Fortress 2 dedicated server (app 232250) via SteamCMD.',
            'startup' => './srcds_run -game tf -console -port {{SERVER_PORT}} +map {{SRCDS_MAP}} +maxplayers {{MAX_PLAYERS}}',
            'docker_images' => [
                'Source' => 'ghcr.io/skyportsh/games:source',
            ],
            'features' => [],
            'config_files' => '{}',
            'config_startup' => '{"done":"VAC secure mode is activated"}',
            'config_logs' => '{}',
            'config_stop' => 'quit',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -eo pipefail

apt update
apt install -y curl tar lib32gcc-s1 lib32stdc++6

mkdir -p /mnt/server/steamcmd
cd /mnt/server/steamcmd
# The SteamCMD bootstrap archive has no published checksum from Valve; it is fetched
# over HTTPS with --fail, and SteamCMD then validates the game files it installs.
curl -fsSL https://steamcdn-a.akamaihd.net/client/installer/steamcmd_linux.tar.gz | tar -xz

# SteamCMD often fails on its first run while self-updating or before appinfo is cached, so prime and retry.
./steamcmd.sh +quit || true
for attempt in 1 2 3; do
    if ./steamcmd.sh +@sSteamCmdForcePlatformType linux +force_install_dir /mnt/server +login anonymous +app_info_update 1 +app_update 232250 validate +quit; then
        exit 0
    fi
    echo "SteamCMD attempt ${attempt} failed."
    sleep 3
done
exit 1
BASH,
            'variables' => [
                [
                    'name' => 'Map',
                    'description' => 'Initial map to load.',
                    'env_variable' => 'SRCDS_MAP',
                    'default_value' => 'cp_badlands',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:64',
                    'field_type' => 'text',
                ],
                [
                    'name' => 'Max Players',
                    'description' => 'Maximum number of players.',
                    'env_variable' => 'MAX_PLAYERS',
                    'default_value' => '24',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|integer|min:1|max:64',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'game-hytale',
            'category' => 'game',
            'icon' => 'gem',
            'name' => 'Hytale',
            'author' => 'skyport',
            'description' => 'Hytale runtime image scaffold. Drop your build into /mnt/server after install.',
            'startup' => './start.sh',
            'docker_images' => [
                'Hytale' => 'ghcr.io/skyportsh/games:hytale',
            ],
            'features' => [],
            'config_files' => '{}',
            'config_startup' => '{"done":"Server ready"}',
            'config_logs' => '{}',
            'config_stop' => 'stop',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -eo pipefail

cd /mnt/server
cat > start.sh <<'SH'
#!/bin/bash
echo "Hytale starter — drop your build into /mnt/server then customise this start.sh"
sleep infinity
SH
chmod +x start.sh
BASH,
            'variables' => [],
        ],

        // ─── Runtimes ──────────────────────────────────────────────────────

        [
            'key' => 'runtime-nodejs',
            'category' => 'runtime',
            'icon' => 'terminal',
            'name' => 'Node.js Generic',
            'author' => 'skyport',
            'description' => 'Generic Node.js runtime. Provide an entrypoint file and any deps your app needs.',
            'startup' => '/usr/local/bin/node /home/container/{{NODE_ENTRY}}',
            'docker_images' => [
                'Node 20' => 'ghcr.io/skyportsh/images:nodejs_20',
                'Node 18' => 'ghcr.io/skyportsh/images:nodejs_18',
            ],
            'features' => [],
            'config_files' => '{}',
            'config_startup' => '{"done":"listening on"}',
            'config_logs' => '{}',
            'config_stop' => '^C',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -eo pipefail

cd /mnt/server
cat > index.js <<'JS'
const port = process.env.SERVER_PORT || 3000;
const http = require('http');
http.createServer((req, res) => {
    res.writeHead(200, { 'Content-Type': 'text/plain' });
    res.end('Hello from Skyport Node.js generic\n');
}).listen(port, '0.0.0.0', () => console.log('listening on ' + port));
JS
BASH,
            'variables' => [
                [
                    'name' => 'Entrypoint',
                    'description' => 'JavaScript file to execute on start.',
                    'env_variable' => 'NODE_ENTRY',
                    'default_value' => 'index.js',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:128',
                    'field_type' => 'text',
                ],
            ],
        ],

        [
            'key' => 'runtime-python',
            'category' => 'runtime',
            'icon' => 'terminal',
            'name' => 'Python Generic',
            'author' => 'skyport',
            'description' => 'Generic Python runtime. Provide a script and optional requirements.txt.',
            'startup' => 'python3 /home/container/{{PY_ENTRY}}',
            'docker_images' => [
                'Python 3.11' => 'ghcr.io/skyportsh/images:python_3.11',
                'Python 3.10' => 'ghcr.io/skyportsh/images:python_3.10',
            ],
            'features' => [],
            'config_files' => '{}',
            'config_startup' => '{"done":"Running on"}',
            'config_logs' => '{}',
            'config_stop' => '^C',
            'install_container' => 'ghcr.io/skyportsh/installers:debian',
            'install_entrypoint' => 'bash',
            'install_script' => <<<'BASH'
#!/bin/bash
set -eo pipefail

cd /mnt/server
cat > main.py <<'PY'
import os
from http.server import BaseHTTPRequestHandler, HTTPServer

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'Hello from Skyport Python generic\n')

port = int(os.environ.get('SERVER_PORT', '8000'))
print(f'Running on 0.0.0.0:{port}')
HTTPServer(('0.0.0.0', port), Handler).serve_forever()
PY
BASH,
            'variables' => [
                [
                    'name' => 'Entrypoint',
                    'description' => 'Python file to execute on start.',
                    'env_variable' => 'PY_ENTRY',
                    'default_value' => 'main.py',
                    'user_viewable' => true,
                    'user_editable' => true,
                    'rules' => 'required|string|max:128',
                    'field_type' => 'text',
                ],
            ],
        ],

    ],
];
