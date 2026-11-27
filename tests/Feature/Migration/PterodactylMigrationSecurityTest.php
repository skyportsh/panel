<?php

declare(strict_types=1);

use App\Models\User;
use Illuminate\Encryption\Encrypter;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Hash;
use Laravel\Fortify\Contracts\TwoFactorAuthenticationProvider;
use Laravel\Fortify\Fortify;
use PragmaRX\Google2FA\Google2FA;

function createMockPterodactylDatabase(): PDO
{
    $pdo = new PDO('sqlite::memory:');
    $pdo->setAttribute(PDO::ATTR_ERRMODE, PDO::ERRMODE_EXCEPTION);

    $pdo->exec('CREATE TABLE users (
        id INTEGER PRIMARY KEY,
        name_first TEXT,
        name_last TEXT,
        email TEXT,
        password TEXT,
        root_admin INTEGER DEFAULT 0,
        use_totp INTEGER DEFAULT 0,
        totp_secret TEXT NULL,
        totp_authenticated_at TEXT NULL,
        created_at TEXT
    )');

    $pdo->exec('CREATE TABLE locations (id INTEGER PRIMARY KEY, short TEXT)');
    $pdo->exec('CREATE TABLE nodes (id INTEGER PRIMARY KEY, name TEXT, fqdn TEXT, daemonListen INTEGER, daemonSFTP INTEGER, scheme TEXT, location_id INTEGER)');
    $pdo->exec('CREATE TABLE eggs (id INTEGER PRIMARY KEY, name TEXT, author TEXT, startup TEXT, config_stop TEXT, docker_images TEXT, script_container TEXT, script_entry TEXT, script_install TEXT)');
    $pdo->exec('CREATE TABLE allocations (id INTEGER PRIMARY KEY, node_id INTEGER, ip TEXT, port INTEGER, ip_alias TEXT NULL)');
    $pdo->exec('CREATE TABLE servers (id INTEGER PRIMARY KEY, name TEXT, memory INTEGER, disk INTEGER, cpu INTEGER, owner_id INTEGER, node_id INTEGER, egg_id INTEGER, allocation_id INTEGER, image TEXT)');

    $pdo->exec("INSERT INTO locations (id, short) VALUES (1, 'Paris, FR')");
    $pdo->exec("INSERT INTO nodes (id, name, fqdn, daemonListen, daemonSFTP, scheme, location_id) VALUES (1, 'Node 1', 'node1.example.com', 8080, 2022, 'https', 1)");
    $pdo->exec("INSERT INTO eggs (id, name, author, startup, config_stop, docker_images, script_container, script_entry, script_install) VALUES (1, 'Paper', 'ptero@example.com', 'java -jar server.jar', 'stop', '{\"Java 21\":\"ghcr.io/pterodactyl/yolks:java_21\"}', 'alpine', 'ash', 'echo ok')");
    $pdo->exec("INSERT INTO allocations (id, node_id, ip, port, ip_alias) VALUES (1, 1, '0.0.0.0', 25565, NULL)");

    return $pdo;
}

function loadMigrationLibrary(): void
{
    if (! defined('SKYPORT_MIGRATE_LIBRARY_ONLY')) {
        define('SKYPORT_MIGRATE_LIBRARY_ONLY', true);
    }

    $scriptPath = dirname(base_path()).'/installer/lib/migrate-data.php';

    if (! file_exists($scriptPath)) {
        test()->markTestSkipped('installer/lib/migrate-data.php not present alongside panel repository.');
    }

    require_once $scriptPath;
}

test('pre-registered unverified account does not receive victim servers or admin role on migration', function () {
    loadMigrationLibrary();

    // Attacker pre-registers on Skyport with victim's email via open Fortify registration
    $this->post(route('register.store'), [
        'name' => 'Attacker',
        'email' => 'victim@example.com',
        'password' => 'AttackerPass123!',
        'password_confirmation' => 'AttackerPass123!',
    ]);
    $this->post(route('logout'));

    $attacker = User::query()->where('email', 'victim@example.com')->firstOrFail();
    expect($attacker->email_verified_at)->toBeNull();
    expect($attacker->is_admin)->toBeFalse();

    $ptero = createMockPterodactylDatabase();
    $victimHash = password_hash('VictimPteroPass123!', PASSWORD_BCRYPT);
    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, created_at) VALUES (10, ?, ?, ?, ?, 1, 0, ?)');
    $stmt->execute(['Victim', 'Admin', 'Victim@Example.com', $victimHash, '2025-01-01 00:00:00']);
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (100, 'Victim Prod Server', 4096, 20480, 200, 10, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");

    $logs = [];
    $results = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg) use (&$logs): void {
            $logs[] = $msg;
        },
    ]);

    expect($results['users'])->toBe(0);
    expect($results['users_conflicted'])->toBe(1);
    expect($results['servers'])->toBe(0);
    expect($results['servers_skipped'])->toBe(1);

    $attacker->refresh();
    expect($attacker->servers()->count())->toBe(0);
    expect($attacker->is_admin)->toBeFalse();
    expect(DB::table('servers')->count())->toBe(0);
    expect(implode("\n", $logs))->toContain('CONFLICT:');
});

test('explicit overwrite flag replaces colliding credentials, 2FA, and evicts attacker sessions and passkeys', function () {
    loadMigrationLibrary();

    $attacker = User::factory()->unverified()->create([
        'name' => 'Attacker',
        'email' => 'victim@example.com',
        'password' => Hash::make('AttackerPass123!'),
        'is_admin' => false,
        'remember_token' => 'attacker-remember-token',
    ]);

    DB::table('sessions')->insert([
        'id' => 'attacker-session-1',
        'user_id' => $attacker->id,
        'ip_address' => '127.0.0.1',
        'user_agent' => 'AttackerBrowser',
        'payload' => base64_encode('payload'),
        'last_activity' => time(),
    ]);

    DB::table('passkeys')->insert([
        'user_id' => $attacker->id,
        'name' => 'Attacker Key',
        'credential_id' => 'attacker-cred-1',
        'public_key' => 'fake-key',
        'counter' => 0,
        'created_at' => now(),
        'updated_at' => now(),
    ]);

    DB::table('password_reset_tokens')->insert([
        'email' => 'victim@example.com',
        'token' => 'attacker-reset-token',
        'created_at' => now(),
    ]);

    $pteroRawKey = random_bytes(32);
    $pteroAppKey = 'base64:'.base64_encode($pteroRawKey);
    $pteroEncrypter = new Encrypter($pteroRawKey, 'AES-256-CBC');
    $totpPlain = 'JBSWY3DPEHPK3PXP';

    $ptero = createMockPterodactylDatabase();
    $victimHash = password_hash('VictimPteroPass123!', PASSWORD_BCRYPT);
    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, totp_secret, totp_authenticated_at, created_at) VALUES (10, ?, ?, ?, ?, 1, 1, ?, ?, ?)');
    $stmt->execute(['Victim', 'Owner', 'victim@example.com', $victimHash, $pteroEncrypter->encrypt($totpPlain), '2025-06-01 12:00:00', '2025-01-01 00:00:00']);
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (100, 'Victim Server', 2048, 10240, 100, 10, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");

    $results = skyport_migrate_from_pterodactyl($ptero, [
        'ptero_app_key' => $pteroAppKey,
        'overwrite_existing_users' => true,
        'logger' => static function (string $msg): void {},
    ]);

    expect($results['users_overwritten'])->toBe(1);
    expect($results['users_2fa_migrated'])->toBe(1);
    expect($results['servers'])->toBe(1);

    $attacker->refresh();
    expect($attacker->is_admin)->toBeTrue();
    expect($attacker->remember_token)->toBeNull();
    expect($attacker->hasEnabledTwoFactorAuthentication())->toBeTrue();
    expect(DB::table('sessions')->where('user_id', $attacker->id)->count())->toBe(0);
    expect(DB::table('passkeys')->where('user_id', $attacker->id)->count())->toBe(0);
    expect(DB::table('password_reset_tokens')->where('email', 'victim@example.com')->count())->toBe(0);

    // Attacker's old password is rejected
    $this->post(route('login.store'), [
        'email' => 'victim@example.com',
        'password' => 'AttackerPass123!',
    ]);
    $this->assertGuest();

    // Victim's password triggers 2FA challenge instead of direct login
    $response = $this->post(route('login.store'), [
        'email' => 'victim@example.com',
        'password' => 'VictimPteroPass123!',
    ]);
    $response->assertRedirect(route('two-factor.login'));
    $this->assertGuest();
});

test('pterodactyl 2FA secrets (serialized and unserialized) are preserved and enforced by Fortify', function () {
    loadMigrationLibrary();

    $pteroRawKey = random_bytes(32);
    $pteroAppKey = 'base64:'.base64_encode($pteroRawKey);
    $pteroEncrypter = new Encrypter($pteroRawKey, 'AES-256-CBC');

    $secretSerialized = 'JBSWY3DPEHPK3PXP';
    $secretRawString = 'MZXW6YTBOI2G45DF';

    $ptero = createMockPterodactylDatabase();
    $hash1 = password_hash('UserOnePass123!', PASSWORD_BCRYPT);
    $hash2 = password_hash('UserTwoPass123!', PASSWORD_BCRYPT);

    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, totp_secret, totp_authenticated_at, created_at) VALUES (?, ?, ?, ?, ?, 0, 1, ?, ?, ?)');
    $stmt->execute([1, 'Alice', 'One', 'alice@example.com', $hash1, $pteroEncrypter->encrypt($secretSerialized), '2025-05-01 00:00:00', '2025-01-01 00:00:00']);
    $stmt->execute([2, 'Bob', 'Two', 'bob@example.com', $hash2, $pteroEncrypter->encryptString($secretRawString), null, '2025-01-01 00:00:00']);

    $results = skyport_migrate_from_pterodactyl($ptero, [
        'ptero_app_key' => $pteroAppKey,
        'logger' => static function (string $msg): void {},
    ]);

    expect($results['users'])->toBe(2);
    expect($results['users_2fa_migrated'])->toBe(2);
    expect($results['users_2fa_locked'])->toBe(0);

    $alice = User::query()->where('email', 'alice@example.com')->firstOrFail();
    $bob = User::query()->where('email', 'bob@example.com')->firstOrFail();

    expect($alice->hasEnabledTwoFactorAuthentication())->toBeTrue();
    expect($bob->hasEnabledTwoFactorAuthentication())->toBeTrue();
    expect($alice->recoveryCodes())->toHaveCount(8);
    expect($bob->recoveryCodes())->toHaveCount(8);

    // Verify Fortify accepts a real TOTP code generated from the original Pterodactyl secret
    $google2fa = new Google2FA;
    $provider = app(TwoFactorAuthenticationProvider::class);
    $aliceSecret = Fortify::currentEncrypter()->decrypt($alice->two_factor_secret);
    $bobSecret = Fortify::currentEncrypter()->decrypt($bob->two_factor_secret);

    expect($aliceSecret)->toBe($secretSerialized);
    expect($bobSecret)->toBe($secretRawString);
    expect($provider->verify($aliceSecret, $google2fa->getCurrentOtp($secretSerialized)))->toBeTrue();
    expect($provider->verify($bobSecret, $google2fa->getCurrentOtp($secretRawString)))->toBeTrue();

    // Live HTTP login must redirect to 2FA challenge, not /home
    $response = $this->post(route('login.store'), [
        'email' => 'alice@example.com',
        'password' => 'UserOnePass123!',
    ]);
    $response->assertRedirect(route('two-factor.login'));
    $this->assertGuest();
});

test('pterodactyl 2FA user fails closed (suspended + password invalidated) when APP_KEY is missing or wrong', function () {
    loadMigrationLibrary();

    $pteroRawKey = random_bytes(32);
    $pteroEncrypter = new Encrypter($pteroRawKey, 'AES-256-CBC');

    $ptero = createMockPterodactylDatabase();
    $pteroPassword = 'ProtectedBy2FAPass123!';
    $pteroHash = password_hash($pteroPassword, PASSWORD_BCRYPT);

    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, totp_secret, created_at) VALUES (1, ?, ?, ?, ?, 1, 1, ?, ?)');
    $stmt->execute(['Carol', 'Admin', 'carol@example.com', $pteroHash, $pteroEncrypter->encrypt('JBSWY3DPEHPK3PXP'), '2025-01-01 00:00:00']);

    $logs = [];
    $results = skyport_migrate_from_pterodactyl($ptero, [
        'ptero_app_key' => null,
        'logger' => static function (string $msg) use (&$logs): void {
            $logs[] = $msg;
        },
    ]);

    expect($results['users'])->toBe(1);
    expect($results['users_2fa_migrated'])->toBe(0);
    expect($results['users_2fa_locked'])->toBe(1);
    expect(implode("\n", $logs))->toContain('SECURITY: Locked user carol@example.com');

    $carol = User::query()->where('email', 'carol@example.com')->firstOrFail();
    expect($carol->isSuspended())->toBeTrue();
    expect(Hash::check($pteroPassword, $carol->password))->toBeFalse();

    // Password-only login MUST fail
    $this->post(route('login.store'), [
        'email' => 'carol@example.com',
        'password' => $pteroPassword,
    ]);
    $this->assertGuest();
});

test('idempotent re-run with matching password hash maps user safely and backfills missing 2FA', function () {
    loadMigrationLibrary();

    $pteroRawKey = random_bytes(32);
    $pteroAppKey = 'base64:'.base64_encode($pteroRawKey);
    $pteroEncrypter = new Encrypter($pteroRawKey, 'AES-256-CBC');
    $pteroHash = password_hash('ExistingPteroPass123!', PASSWORD_BCRYPT);

    // Simulate a previously migrated user whose 2FA was missing
    $existing = User::factory()->create([
        'email' => 'dave@example.com',
        'password' => $pteroHash,
        'two_factor_secret' => null,
        'two_factor_confirmed_at' => null,
    ]);
    // Write raw bcrypt hash directly to bypass 'hashed' cast re-hashing
    DB::table('users')->where('id', $existing->id)->update(['password' => $pteroHash]);

    $ptero = createMockPterodactylDatabase();
    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, totp_secret, created_at) VALUES (5, ?, ?, ?, ?, 0, 1, ?, ?)');
    $stmt->execute(['Dave', 'User', 'dave@example.com', $pteroHash, $pteroEncrypter->encrypt('JBSWY3DPEHPK3PXP'), '2025-01-01 00:00:00']);
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (55, 'Dave Server', 1024, 5120, 100, 5, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");

    $results = skyport_migrate_from_pterodactyl($ptero, [
        'ptero_app_key' => $pteroAppKey,
        'logger' => static function (string $msg): void {},
    ]);

    expect($results['users'])->toBe(0);
    expect($results['users_conflicted'])->toBe(0);
    expect($results['users_2fa_migrated'])->toBe(1);
    expect($results['servers'])->toBe(1);

    $existing->refresh();
    expect($existing->hasEnabledTwoFactorAuthentication())->toBeTrue();
    expect($existing->servers()->count())->toBe(1);
});

test('regular pterodactyl user without 2FA migrates cleanly and can log in with existing password', function () {
    loadMigrationLibrary();

    $ptero = createMockPterodactylDatabase();
    $pteroPassword = 'RegularUserPass123!';
    $pteroHash = password_hash($pteroPassword, PASSWORD_BCRYPT);

    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, created_at) VALUES (7, ?, ?, ?, ?, 0, 0, ?)');
    $stmt->execute(['Eve', 'Player', 'eve@example.com', $pteroHash, '2025-01-01 00:00:00']);
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (77, 'Eve Server', 1024, 5120, 100, 7, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");

    $results = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);

    expect($results['users'])->toBe(1);
    expect($results['servers'])->toBe(1);

    $response = $this->post(route('login.store'), [
        'email' => 'eve@example.com',
        'password' => $pteroPassword,
    ]);

    $this->assertAuthenticated();
    $response->assertRedirect(route('home', absolute: false));
});

test('idempotent re-run enforces 2FA when existing account has unconfirmed two_factor_secret', function () {
    loadMigrationLibrary();

    $pteroRawKey = random_bytes(32);
    $pteroEncrypter = new Encrypter($pteroRawKey, 'AES-256-CBC');
    $pteroHash = password_hash('Unconfirmed2FAPass123!', PASSWORD_BCRYPT);

    $existing = User::factory()->create([
        'email' => 'frank@example.com',
        'two_factor_secret' => Fortify::currentEncrypter()->encrypt('JBSWY3DPEHPK3PXP'),
        'two_factor_confirmed_at' => null,
    ]);
    DB::table('users')->where('id', $existing->id)->update(['password' => $pteroHash]);

    expect($existing->hasEnabledTwoFactorAuthentication())->toBeFalse();

    $ptero = createMockPterodactylDatabase();
    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, totp_secret, created_at) VALUES (8, ?, ?, ?, ?, 0, 1, ?, ?)');
    $stmt->execute(['Frank', 'User', 'frank@example.com', $pteroHash, $pteroEncrypter->encrypt('JBSWY3DPEHPK3PXP'), '2025-01-01 00:00:00']);

    // Without valid PTERO_APP_KEY, must fail closed instead of leaving unconfirmed 2FA open
    $results = skyport_migrate_from_pterodactyl($ptero, [
        'ptero_app_key' => 'base64:'.base64_encode(random_bytes(32)),
        'logger' => static function (string $msg): void {},
    ]);

    expect($results['users_2fa_locked'])->toBe(1);
    $existing->refresh();
    expect($existing->isSuspended())->toBeTrue();
    expect($existing->two_factor_secret)->toBeNull();
    expect(Hash::check('Unconfirmed2FAPass123!', $existing->password))->toBeFalse();
});

test('re-running migration does not duplicate servers and links allocation server_id', function () {
    loadMigrationLibrary();

    $ptero = createMockPterodactylDatabase();
    $pteroHash = password_hash('IdempotentPass123!', PASSWORD_BCRYPT);

    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, created_at) VALUES (9, ?, ?, ?, ?, 0, 0, ?)');
    $stmt->execute(['Grace', 'Owner', 'grace@example.com', $pteroHash, '2025-01-01 00:00:00']);
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (99, 'Grace Server', 2048, 10240, 100, 9, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");

    $first = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);
    $second = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);

    expect($first['servers'])->toBe(1);
    expect($second['servers'])->toBe(0);
    expect(DB::table('servers')->count())->toBe(1);

    $server = DB::table('servers')->first();
    $allocation = DB::table('allocations')->where('id', $server->allocation_id)->first();
    expect($allocation->server_id)->toBe($server->id);
});

test('pterodactyl 2FA user with null totp_secret or wrong APP_KEY fails closed', function () {
    loadMigrationLibrary();

    $pteroRawKey = random_bytes(32);
    $wrongKey = 'base64:'.base64_encode(random_bytes(32));
    $pteroEncrypter = new Encrypter($pteroRawKey, 'AES-256-CBC');

    $ptero = createMockPterodactylDatabase();
    $hashNullSecret = password_hash('NullSecretPass123!', PASSWORD_BCRYPT);
    $hashWrongKey = password_hash('WrongKeyPass123!', PASSWORD_BCRYPT);

    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, totp_secret, created_at) VALUES (?, ?, ?, ?, ?, 0, 1, ?, ?)');
    $stmt->execute([11, 'Null', 'Secret', 'nullsecret@example.com', $hashNullSecret, null, '2025-01-01 00:00:00']);
    $stmt->execute([12, 'Wrong', 'Key', 'wrongkey@example.com', $hashWrongKey, $pteroEncrypter->encrypt('JBSWY3DPEHPK3PXP'), '2025-01-01 00:00:00']);

    $results = skyport_migrate_from_pterodactyl($ptero, [
        'ptero_app_key' => $wrongKey,
        'logger' => static function (string $msg): void {},
    ]);

    expect($results['users'])->toBe(2);
    expect($results['users_2fa_locked'])->toBe(2);
    expect($results['users_2fa_migrated'])->toBe(0);

    $u1 = User::query()->where('email', 'nullsecret@example.com')->firstOrFail();
    $u2 = User::query()->where('email', 'wrongkey@example.com')->firstOrFail();
    expect($u1->isSuspended())->toBeTrue();
    expect($u2->isSuspended())->toBeTrue();
    expect(Hash::check('NullSecretPass123!', $u1->password))->toBeFalse();
    expect(Hash::check('WrongKeyPass123!', $u2->password))->toBeFalse();
});

test('empty password hash on existing and pterodactyl user never matches as same account', function () {
    loadMigrationLibrary();

    $existing = User::factory()->create(['email' => 'emptypass@example.com']);
    DB::table('users')->where('id', $existing->id)->update(['password' => '']);

    $ptero = createMockPterodactylDatabase();
    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, created_at) VALUES (20, ?, ?, ?, ?, 0, 0, ?)');
    $stmt->execute(['Empty', 'Pass', 'emptypass@example.com', '', '2025-01-01 00:00:00']);
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (200, 'Empty Pass Server', 1024, 5120, 100, 20, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");

    $results = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);

    expect($results['users_conflicted'])->toBe(1);
    expect($results['servers'])->toBe(0);
    expect($results['servers_skipped'])->toBe(1);
});

test('same-name servers on the same node with distinct allocations are both migrated without duplication on re-run', function () {
    loadMigrationLibrary();

    $ptero = createMockPterodactylDatabase();
    $pteroHash = password_hash('MultiServerPass123!', PASSWORD_BCRYPT);

    $ptero->exec("INSERT INTO allocations (id, node_id, ip, port, ip_alias) VALUES (2, 1, '0.0.0.0', 25566, NULL)");
    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, created_at) VALUES (30, ?, ?, ?, ?, 0, 0, ?)');
    $stmt->execute(['Multi', 'Owner', 'multi@example.com', $pteroHash, '2025-01-01 00:00:00']);
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (301, 'Minecraft Server', 2048, 10240, 100, 30, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (302, 'Minecraft Server', 2048, 10240, 100, 30, 1, 1, 2, 'ghcr.io/pterodactyl/yolks:java_21')");

    $first = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);
    $second = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);

    expect($first['servers'])->toBe(2);
    expect($first['servers_skipped'])->toBe(0);
    expect($second['servers'])->toBe(0);
    expect(DB::table('servers')->count())->toBe(2);
    expect(DB::table('allocations')->whereNotNull('server_id')->count())->toBe(2);
});

test('2FA backfill on matched existing user evicts active sessions, passkeys, reset tokens, and remember_token', function () {
    loadMigrationLibrary();

    $pteroRawKey = random_bytes(32);
    $pteroAppKey = 'base64:'.base64_encode($pteroRawKey);
    $pteroEncrypter = new Encrypter($pteroRawKey, 'AES-256-CBC');
    $pteroHash = password_hash('BackfillSessionPass123!', PASSWORD_BCRYPT);

    $existing = User::factory()->create([
        'email' => 'backfill@example.com',
        'two_factor_secret' => null,
        'two_factor_confirmed_at' => null,
        'remember_token' => 'pre-2fa-remember-token',
    ]);
    DB::table('users')->where('id', $existing->id)->update(['password' => $pteroHash]);

    DB::table('sessions')->insert([
        'id' => 'pre-2fa-session-1',
        'user_id' => $existing->id,
        'ip_address' => '127.0.0.1',
        'user_agent' => 'Pre2FABrowser',
        'payload' => base64_encode('payload'),
        'last_activity' => time(),
    ]);

    DB::table('passkeys')->insert([
        'user_id' => $existing->id,
        'name' => 'Pre2FA Key',
        'credential_id' => 'pre-2fa-cred-1',
        'public_key' => 'fake-key',
        'counter' => 0,
        'created_at' => now(),
        'updated_at' => now(),
    ]);

    DB::table('password_reset_tokens')->insert([
        'email' => 'backfill@example.com',
        'token' => 'pre-2fa-reset-token',
        'created_at' => now(),
    ]);

    $ptero = createMockPterodactylDatabase();
    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, totp_secret, created_at) VALUES (40, ?, ?, ?, ?, 0, 1, ?, ?)');
    $stmt->execute(['Backfill', 'User', 'backfill@example.com', $pteroHash, $pteroEncrypter->encrypt('JBSWY3DPEHPK3PXP'), '2025-01-01 00:00:00']);

    $results = skyport_migrate_from_pterodactyl($ptero, [
        'ptero_app_key' => $pteroAppKey,
        'logger' => static function (string $msg): void {},
    ]);

    expect($results['users_2fa_migrated'])->toBe(1);

    $existing->refresh();
    expect($existing->hasEnabledTwoFactorAuthentication())->toBeTrue();
    expect($existing->remember_token)->toBeNull();
    expect(DB::table('sessions')->where('user_id', $existing->id)->count())->toBe(0);
    expect(DB::table('passkeys')->where('user_id', $existing->id)->count())->toBe(0);
    expect(DB::table('password_reset_tokens')->where('email', 'backfill@example.com')->count())->toBe(0);
});

test('allocation already owned by another server detaches on run 1 and does not duplicate on run 2', function () {
    loadMigrationLibrary();

    $ptero = createMockPterodactylDatabase();
    $ownerAHash = password_hash('OwnerAPass123!', PASSWORD_BCRYPT);
    $ownerBHash = password_hash('OwnerBPass123!', PASSWORD_BCRYPT);

    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, created_at) VALUES (?, ?, ?, ?, ?, 0, 0, ?)');
    $stmt->execute([50, 'Owner', 'A', 'ownera@example.com', $ownerAHash, '2025-01-01 00:00:00']);
    $stmt->execute([51, 'Owner', 'B', 'ownerb@example.com', $ownerBHash, '2025-01-01 00:00:00']);

    // Both servers reference Pterodactyl allocation 1; Owner A claims it first, Owner B must detach
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (501, 'Owner A Server', 2048, 10240, 100, 50, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (502, 'Owner B Server', 2048, 10240, 100, 51, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");

    $first = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);
    $second = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);

    expect($first['servers'])->toBe(2);
    expect($second['servers'])->toBe(0);
    expect(DB::table('servers')->count())->toBe(2);

    $serverA = DB::table('servers')->where('name', 'Owner A Server')->first();
    $serverB = DB::table('servers')->where('name', 'Owner B Server')->first();
    expect($serverA->allocation_id)->not->toBeNull();
    expect($serverB->allocation_id)->toBeNull();
    expect(DB::table('allocations')->where('id', $serverA->allocation_id)->value('server_id'))->toBe($serverA->id);
});

test('same-name servers where one has a mapped allocation and one has null allocation both migrate without duplication', function () {
    loadMigrationLibrary();

    $ptero = createMockPterodactylDatabase();
    $pteroHash = password_hash('NullAllocPass123!', PASSWORD_BCRYPT);

    $stmt = $ptero->prepare('INSERT INTO users (id, name_first, name_last, email, password, root_admin, use_totp, created_at) VALUES (60, ?, ?, ?, ?, 0, 0, ?)');
    $stmt->execute(['Null', 'Alloc', 'nullalloc@example.com', $pteroHash, '2025-01-01 00:00:00']);

    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (601, 'Shared Name', 2048, 10240, 100, 60, 1, 1, 1, 'ghcr.io/pterodactyl/yolks:java_21')");
    $ptero->exec("INSERT INTO servers (id, name, memory, disk, cpu, owner_id, node_id, egg_id, allocation_id, image) VALUES (602, 'Shared Name', 2048, 10240, 100, 60, 1, 1, NULL, 'ghcr.io/pterodactyl/yolks:java_21')");

    $first = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);
    $second = skyport_migrate_from_pterodactyl($ptero, [
        'logger' => static function (string $msg): void {},
    ]);

    expect($first['servers'])->toBe(2);
    expect($first['servers_skipped'])->toBe(0);
    expect($second['servers'])->toBe(0);
    expect(DB::table('servers')->where('name', 'Shared Name')->count())->toBe(2);
    expect(DB::table('servers')->where('name', 'Shared Name')->whereNotNull('allocation_id')->count())->toBe(1);
    expect(DB::table('servers')->where('name', 'Shared Name')->whereNull('allocation_id')->count())->toBe(1);
});
