<?php

declare(strict_types=1);

/**
 * Schema dumper — PHP side.
 *
 * Emits the *logical* schema (tables, columns, keys) rather than a dialect dump,
 * so the MySQL/MariaDB schema used in development can be compared against a
 * Postgres schema used in production, and both against the Rust migrations.
 *
 * Usage:
 *   php tools/schema/php.php [--app=<checkout>] [--connection=mysql] > schema.json
 */

use Illuminate\Contracts\Console\Kernel;
use Illuminate\Database\Connection;
use Illuminate\Support\Facades\DB;

$app = null;
$connection = null;

foreach (array_slice((array) $_SERVER['argv'], 1) as $arg) {
    if (str_starts_with($arg, '--app=')) {
        $app = substr($arg, strlen('--app='));
    }
    if (str_starts_with($arg, '--connection=')) {
        $connection = substr($arg, strlen('--connection='));
    }
}

$app ??= getenv('CORED_PHP_APP') ?: dirname(__DIR__, 4).'/cored-backend';

if (! is_file($app.'/vendor/autoload.php')) {
    fwrite(STDERR, "PHP application not found at {$app}; pass --app=<path>\n");
    exit(1);
}

require $app.'/vendor/autoload.php';

/** @var \Illuminate\Foundation\Application $application */
$application = require $app.'/bootstrap/app.php';
$application->make(Kernel::class)->bootstrap();

$db = $connection !== null ? DB::connection($connection) : DB::connection();
$driver = $db->getDriverName();

$tables = [];

if ($driver === 'sqlite') {
    foreach ($db->select("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'") as $row) {
        $name = array_values((array) $row)[0];
        $tables[$name] = dumpTable($db, $driver, $name);
    }
} else {
    foreach ($db->select('SHOW TABLES') as $row) {
        $name = array_values((array) $row)[0];
        $tables[$name] = dumpTable($db, $driver, $name);
    }
}

ksort($tables);

echo json_encode(
    [
        'driver' => $driver,
        'tables' => $tables,
    ],
    JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRETTY_PRINT,
)."\n";

/**
 * @return array{columns: list<array<string, mixed>>, primary_key: list<string>, indexes: list<array<string, mixed>>, foreign_keys: list<array<string, mixed>>}
 */
function dumpTable(Connection $db, string $driver, string $table): array
{
    $columns = [];
    $primary = [];
    $indexes = [];
    $foreignKeys = [];

    if ($driver === 'mysql' || $driver === 'mariadb') {
        foreach ($db->select("SHOW FULL COLUMNS FROM `{$table}`") as $column) {
            $row = (array) $column;
            $columns[] = [
                'name' => $row['Field'],
                'type' => normalizeType((string) $row['Type']),
                'nullable' => $row['Null'] === 'YES',
                'default' => normalizeDefault($row['Default']),
                'auto_increment' => str_contains((string) $row['Extra'], 'auto_increment'),
            ];
        }

        foreach ($db->select("SHOW INDEX FROM `{$table}`") as $index) {
            $row = (array) $index;
            if ((string) $row['Key_name'] === 'PRIMARY') {
                $primary[(int) $row['Seq_in_index'] - 1] = $row['Column_name'];
                continue;
            }
            $indexes[$row['Key_name']]['name'] = $row['Key_name'];
            $indexes[$row['Key_name']]['unique'] = ((int) $row['Non_unique']) === 0;
            $indexes[$row['Key_name']]['columns'][(int) $row['Seq_in_index'] - 1] = $row['Column_name'];
        }

        foreach ($db->select(
            'SELECT k.CONSTRAINT_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME, k.ORDINAL_POSITION, r.DELETE_RULE, r.UPDATE_RULE
             FROM information_schema.KEY_COLUMN_USAGE k
             JOIN information_schema.REFERENTIAL_CONSTRAINTS r
               ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME
             WHERE k.TABLE_SCHEMA = DATABASE() AND k.TABLE_NAME = ? AND k.REFERENCED_TABLE_NAME IS NOT NULL
             ORDER BY k.CONSTRAINT_NAME, k.ORDINAL_POSITION',
            [$table],
        ) as $fk) {
            $row = (array) $fk;
            $foreignKeys[$row['CONSTRAINT_NAME']]['name'] = $row['CONSTRAINT_NAME'];
            $foreignKeys[$row['CONSTRAINT_NAME']]['table'] = $row['REFERENCED_TABLE_NAME'];
            $foreignKeys[$row['CONSTRAINT_NAME']]['on_delete'] = strtolower((string) $row['DELETE_RULE']);
            $foreignKeys[$row['CONSTRAINT_NAME']]['on_update'] = strtolower((string) $row['UPDATE_RULE']);
            $foreignKeys[$row['CONSTRAINT_NAME']]['columns'][] = $row['COLUMN_NAME'];
            $foreignKeys[$row['CONSTRAINT_NAME']]['referenced_columns'][] = $row['REFERENCED_COLUMN_NAME'];
        }
    } elseif ($driver === 'sqlite') {
        foreach ($db->select('PRAGMA table_info('.quoteIdentifier($table).')') as $column) {
            $row = (array) $column;
            $columns[] = [
                'name' => $row['name'],
                'type' => normalizeType((string) $row['type']),
                'nullable' => ((int) $row['notnull']) === 0,
                'default' => normalizeDefault($row['dflt_value']),
                'auto_increment' => ((int) $row['pk']) === 1 && stripos((string) $row['type'], 'int') !== false,
            ];
        }

        foreach ($db->select('PRAGMA index_list('.quoteIdentifier($table).')') as $index) {
            $row = (array) $index;
            $name = (string) $row['name'];
            $columns_of_index = [];
            foreach ($db->select('PRAGMA index_info('.quoteIdentifier($name).')') as $part) {
                $column = (array) $part;
                $columns_of_index[(int) $column['seqno']] = $column['name'];
            }
            ksort($columns_of_index);

            if (str_starts_with($name, 'sqlite_autoindex')) {
                // The auto-index mirrors a constraint the blueprint declared: `origin = pk` is the
                // primary key, `origin = u` the unique index a later `create` cannot name.
                if (((int) $row['origin']) === 0) {
                    $primary = array_values($columns_of_index);
                } elseif (((int) $row['origin']) === 1) {
                    $indexes[] = ['name' => $name, 'unique' => true, 'columns' => array_values($columns_of_index)];
                }

                continue;
            }

            if (((int) $row['origin']) === 1) {
                $primary = array_values($columns_of_index);

                continue;
            }

            $indexes[$name]['name'] = $name;
            $indexes[$name]['unique'] = ((int) $row['unique']) === 1;
            $indexes[$name]['columns'] = array_values($columns_of_index);
        }

        $foreignKeys = sqliteForeignKeys($db, $table);
    } else {
        throw new RuntimeException("Unsupported driver {$driver}; extend the dumper before using it.");
    }

    ksort($primary);
    foreach ($indexes as &$index) {
        ksort($index['columns']);
        $index['columns'] = array_values($index['columns']);
    }
    unset($index);

    $foreignKeys = array_values($foreignKeys);
    usort($foreignKeys, static fn (array $a, array $b): int => strcmp((string) $a['name'], (string) $b['name']));
    usort($indexes, static fn (array $a, array $b): int => strcmp((string) $a['name'], (string) $b['name']));

    return [
        'columns' => $columns,
        'primary_key' => array_values($primary),
        'indexes' => array_values($indexes),
        'foreign_keys' => $foreignKeys,
    ];
}

/**
 * `PRAGMA foreign_key_list` names the action the constraint declares, so a `cascadeOnUpdate()`
 * survives the round trip that PHP's blueprint wrote.
 *
 * @return array<string, array<string, mixed>>
 */
function sqliteForeignKeys(Connection $db, string $table): array
{
    $foreignKeys = [];

    foreach ($db->select('PRAGMA foreign_key_list('.quoteIdentifier($table).')') as $fk) {
        $row = (array) $fk;
        $name = 'fk_'.$table.'_'.implode('_', array_values(array_filter(
            [$row['table'], $row['from']],
        )));

        $foreignKeys[$name]['name'] = $name;
        $foreignKeys[$name]['table'] = $row['table'];
        $foreignKeys[$name]['on_delete'] = strtolower((string) $row['on_delete']);
        $foreignKeys[$name]['on_update'] = strtolower((string) $row['on_update']);
        $foreignKeys[$name]['columns'][] = $row['from'];
        $foreignKeys[$name]['referenced_columns'][] = $row['to'];
        $foreignKeys[$name]['sequence'] = (int) $row['seq'];
    }

    // A composite key's rows are scattered through the list; read them in declaration order.
    foreach ($foreignKeys as &$foreignKey) {
        $sequence = $foreignKey['sequence'];
        $columns = $foreignKey['columns'];
        $referenced = $foreignKey['referenced_columns'];
        $order = array_keys($columns);
        usort($order, static fn (int $a, int $b): int => $sequence[$a] <=> $sequence[$b]);
        $foreignKey['columns'] = array_values(array_map(static fn (int $at): mixed => $columns[$at], $order));
        $foreignKey['referenced_columns'] = array_values(array_map(static fn (int $at): mixed => $referenced[$at], $order));
        unset($foreignKey['sequence']);
    }
    unset($foreignKey);

    return $foreignKeys;
}

function quoteIdentifier(string $name): string
{
    return '"'.str_replace('"', '""', $name).'"';
}

/**
 * Collapse dialect-specific names into a portable logical type:
 *   bigint unsigned  -> bigint
 *   varchar(255)     -> varchar(255)
 *   tinyint(1)       -> boolean
 *   char(36)         -> uuid  (project convention: UUIDs are CHAR(36))
 */
function normalizeType(string $type): string
{
    $type = strtolower(trim($type));
    $type = preg_replace('/\s+unsigned/', '', $type) ?? $type;

    if ($type === 'tinyint(1)') {
        return 'boolean';
    }

    if (preg_match('/^char\(36\)$/', $type) === 1) {
        return 'uuid';
    }

    return $type;
}

function normalizeDefault(mixed $default): mixed
{
    if ($default === null) {
        return null;
    }

    // SQLite reports the DDL literal (`'0'`, `false`); the value is what the contract compares.
    return trim((string) $default, "'\"");
}
