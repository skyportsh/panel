<?php

namespace App\Services\Database;

use App\Contracts\DatabaseProvisioner;
use App\Models\DatabaseHost;
use App\Models\ServerDatabase;
use App\Rules\ValidNodeFqdn;
use InvalidArgumentException;
use PDO;
use Pdo\Mysql;
use PDOException;
use RuntimeException;
use Throwable;

class PdoDatabaseProvisioner implements DatabaseProvisioner
{
    public function testConnection(DatabaseHost $host): void
    {
        $pdo = $this->connect($host);

        try {
            $pdo->query('SELECT 1');
        } catch (PDOException $exception) {
            throw new RuntimeException($this->sanitizeMessage($exception->getMessage(), $host->password), 0, $exception);
        }
    }

    public function createDatabase(DatabaseHost $host, ServerDatabase $database, string $plainPassword): void
    {
        $this->assertValidDatabaseName($database->database);
        $this->assertValidUsername($database->username);
        $this->assertValidRemote($database->remote);
        $this->assertValidPassword($plainPassword);

        $pdo = $this->connect($host);
        $quotedDb = '`'.$database->database.'`';
        $quotedUser = $pdo->quote($database->username);
        $quotedRemote = $pdo->quote($database->remote);
        $quotedPassword = $pdo->quote($plainPassword);

        if ($quotedUser === false || $quotedRemote === false || $quotedPassword === false) {
            throw new RuntimeException('Failed to quote database credentials.');
        }

        $databaseCreated = false;
        $userCreated = false;

        try {
            $pdo->exec("CREATE DATABASE {$quotedDb}");
            $databaseCreated = true;

            $pdo->exec("CREATE USER {$quotedUser}@{$quotedRemote} IDENTIFIED BY {$quotedPassword}");
            $userCreated = true;

            $pdo->exec("GRANT ALL PRIVILEGES ON {$quotedDb}.* TO {$quotedUser}@{$quotedRemote}");
            $pdo->exec('FLUSH PRIVILEGES');
        } catch (Throwable $exception) {
            if ($userCreated) {
                $this->bestEffortExec($pdo, "DROP USER IF EXISTS {$quotedUser}@{$quotedRemote}");
            }

            if ($databaseCreated) {
                $this->bestEffortExec($pdo, "DROP DATABASE IF EXISTS {$quotedDb}");
            }

            throw new RuntimeException(
                $this->sanitizeMessage($exception->getMessage(), $host->password, $plainPassword),
                0,
                $exception,
            );
        }
    }

    public function rotatePassword(DatabaseHost $host, ServerDatabase $database, string $newPlainPassword): void
    {
        $this->assertValidUsername($database->username);
        $this->assertValidRemote($database->remote);
        $this->assertValidPassword($newPlainPassword);

        $pdo = $this->connect($host);
        $quotedUser = $pdo->quote($database->username);
        $quotedRemote = $pdo->quote($database->remote);
        $quotedPassword = $pdo->quote($newPlainPassword);

        if ($quotedUser === false || $quotedRemote === false || $quotedPassword === false) {
            throw new RuntimeException('Failed to quote database credentials.');
        }

        try {
            $pdo->exec("ALTER USER {$quotedUser}@{$quotedRemote} IDENTIFIED BY {$quotedPassword}");
            $pdo->exec('FLUSH PRIVILEGES');
        } catch (PDOException $exception) {
            throw new RuntimeException(
                $this->sanitizeMessage($exception->getMessage(), $host->password, $newPlainPassword),
                0,
                $exception,
            );
        }
    }

    public function dropDatabase(DatabaseHost $host, ServerDatabase $database): void
    {
        $this->assertValidDatabaseName($database->database);
        $this->assertValidUsername($database->username);
        $this->assertValidRemote($database->remote);

        $pdo = $this->connect($host);
        $quotedDb = '`'.$database->database.'`';
        $quotedUser = $pdo->quote($database->username);
        $quotedRemote = $pdo->quote($database->remote);

        if ($quotedUser === false || $quotedRemote === false) {
            throw new RuntimeException('Failed to quote database user identifiers.');
        }

        try {
            $pdo->exec("DROP USER IF EXISTS {$quotedUser}@{$quotedRemote}");
            $pdo->exec("DROP DATABASE IF EXISTS {$quotedDb}");
            $pdo->exec('FLUSH PRIVILEGES');
        } catch (PDOException $exception) {
            throw new RuntimeException(
                $this->sanitizeMessage($exception->getMessage(), $host->password),
                0,
                $exception,
            );
        }
    }

    public static function assertValidHost(DatabaseHost $host): void
    {
        if (! ValidNodeFqdn::isValid($host->host)) {
            throw new InvalidArgumentException('The database host address is invalid.');
        }

        if ($host->port < 1 || $host->port > 65535) {
            throw new InvalidArgumentException('The database host port must be between 1 and 65535.');
        }
    }

    public static function assertValidDatabaseName(string $databaseName): void
    {
        if (preg_match('/\A[A-Za-z0-9_]{1,64}\z/', $databaseName) !== 1) {
            throw new InvalidArgumentException('The database name contains invalid characters.');
        }
    }

    public static function assertValidUsername(string $username): void
    {
        if (preg_match('/\A[A-Za-z0-9_]{1,32}\z/', $username) !== 1) {
            throw new InvalidArgumentException('The database username contains invalid characters.');
        }
    }

    public static function assertValidRemote(string $remote): void
    {
        if (
            $remote === ''
            || strlen($remote) > 255
            || str_contains($remote, '..')
            || preg_match('/\A(?:%|localhost|[A-Za-z0-9._%-]+)\z/', $remote) !== 1
        ) {
            throw new InvalidArgumentException('The allowed connection host is invalid.');
        }
    }

    public static function assertValidPassword(string $password): void
    {
        if (preg_match('/\A[A-Za-z0-9]{12,128}\z/', $password) !== 1) {
            throw new InvalidArgumentException('The database password format is invalid.');
        }
    }

    protected function connect(DatabaseHost $host): PDO
    {
        self::assertValidHost($host);

        $dsn = sprintf('mysql:host=%s;port=%d;charset=utf8mb4', $host->host, $host->port);
        $options = [
            PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION,
            PDO::ATTR_TIMEOUT => 5,
            PDO::ATTR_EMULATE_PREPARES => false,
        ];

        if (defined('Pdo\\Mysql::ATTR_MULTI_STATEMENTS')) {
            $options[Mysql::ATTR_MULTI_STATEMENTS] = false;
        } elseif (defined('PDO::MYSQL_ATTR_MULTI_STATEMENTS')) {
            $options[PDO::MYSQL_ATTR_MULTI_STATEMENTS] = false;
        }

        try {
            return new PDO($dsn, $host->username, (string) $host->password, $options);
        } catch (PDOException $exception) {
            throw new RuntimeException(
                $this->sanitizeMessage($exception->getMessage(), $host->password),
                0,
                $exception,
            );
        }
    }

    private function bestEffortExec(PDO $pdo, string $sql): void
    {
        try {
            $pdo->exec($sql);
        } catch (Throwable) {
            // Best-effort compensating rollback when remote provisioning fails mid-flight
        }
    }

    private function sanitizeMessage(string $message, ?string ...$secrets): string
    {
        $sanitized = $message;

        foreach ($secrets as $secret) {
            if (is_string($secret) && $secret !== '') {
                $sanitized = str_replace($secret, '[redacted]', $sanitized);
            }
        }

        return $sanitized !== '' ? $sanitized : 'Unable to communicate with the database host.';
    }
}
