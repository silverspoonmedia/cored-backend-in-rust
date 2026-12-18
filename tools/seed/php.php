<?php

declare(strict_types=1);

namespace Parity\Seed;

use Illuminate\Contracts\Console\Kernel;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

/**
 * Deterministic seed shared with the Rust seeder.
 *
 * Reads `tools/seed/fixtures.json` and writes the same rows (same UUID v7 ids,
 * same timestamps, same pivot sets) as the Rust seeder, so a differential
 * comparison of backend state is meaningful.
 *
 * Usage:
 *   php tools/seed/php.php [--app=<php checkout>] [--fresh] [--dump]
 */
final class DeterministicSeeder
{
    /** @var array<string, mixed> */
    private array $fixtures;

    private Carbon $clock;

    /** @var array<string, string> */
    private array $ids = [];

    public function __construct(string $fixturePath)
    {
        /** @var array<string, mixed> $fixtures */
        $fixtures = json_decode((string) file_get_contents($fixturePath), true, 512, JSON_THROW_ON_ERROR);
        $this->fixtures = $fixtures;
        $this->clock = Carbon::parse((string) $fixtures['clock']['frozen_at'], 'UTC');
    }

    public static function uuidV7From(string $key, Carbon $clock): string
    {
        $hex = substr(hash('sha256', 'cored-parity:'.$key), 0, 32);
        $ms = (int) floor(((float) $clock->getTimestamp() * 1000) + ($clock->micro / 1000));

        $time = str_pad(dechex($ms), 12, '0', STR_PAD_LEFT);
        $hex = substr($time, 0, 8).substr($hex, 8, 4).'7'.substr($hex, 13, 3).substr($hex, 16, 16);
        $variant = dechex((hexdec($hex[16]) & 0x3) | 0x8);
        $hex = substr($hex, 0, 16).$variant.substr($hex, 17);

        return substr($hex, 0, 8).'-'.substr($hex, 8, 4).'-'.substr($hex, 12, 4).'-'.substr($hex, 16, 4).'-'.substr($hex, 20, 12);
    }

    public function run(): void
    {
        Carbon::setTestNow($this->clock);

        $this->seedRoles();
        $this->seedPermissions();
        $this->seedRolePermissions();
        $this->seedUsers();
        $this->seedMenus();
        $this->seedServices();
    }

    private function seedServices(): void
    {
        foreach ($this->fixtures['services'] as $service) {
            $id = $this->id((string) $service['key']);

            DB::table('services')->updateOrInsert(
                ['id' => $id],
                [
                    'code' => $service['code'],
                    'name' => $service['name'],
                    'description' => $service['description'],
                    'billing_interval' => $service['billing_interval'],
                    'fulfillment_target' => $service['fulfillment_target'] ?? null,
                    'entitlement' => $service['entitlement'] ?? null,
                    'plan_kind' => $service['plan_kind'],
                    'storage_bytes' => $service['storage_bytes'],
                    'status' => $service['status'],
                    ...$this->now(),
                ],
            );

            foreach ($service['prices'] as $currency => $amount) {
                DB::table('service_prices')->updateOrInsert(
                    ['id' => $this->id($service['key'].':price:'.$currency)],
                    [
                        'service_id' => $id,
                        'currency' => $currency,
                        'amount' => $amount,
                        ...$this->now(),
                    ],
                );
            }
        }
    }

    private function id(string $key): string
    {
        return $this->ids[$key] ??= self::uuidV7From($key, $this->clock);
    }

    private function now(): array
    {
        $stamp = $this->clock->format('Y-m-d H:i:s');

        return ['created_at' => $stamp, 'updated_at' => $stamp];
    }

    private function seedRoles(): void
    {
        foreach ($this->fixtures['roles'] as $role) {
            DB::table('roles')->updateOrInsert(
                ['name' => $role['name'], 'guard_name' => $role['guard']],
                [
                    'id' => $this->id((string) $role['key']),
                    'domain_kind' => $role['domain_kind'],
                    'level' => $role['level'],
                    ...$this->now(),
                ],
            );
        }
    }

    private function seedPermissions(): void
    {
        foreach ($this->fixtures['permissions'] as $permission) {
            DB::table('permissions')->updateOrInsert(
                ['name' => $permission['name'], 'guard_name' => 'api'],
                [
                    'id' => $this->id((string) $permission['key']),
                    'domain_kind' => 'core',
                    ...$this->now(),
                ],
            );
        }
    }

    private function seedRolePermissions(): void
    {
        foreach ($this->fixtures['role_permissions'] as $roleKey => $permissionNames) {
            $roleId = $this->id((string) $roleKey);

            foreach ($permissionNames as $permissionName) {
                DB::table('role_has_permissions')->updateOrInsert(
                    ['permission_id' => $this->id($this->permissionKeyByName((string) $permissionName)), 'role_id' => $roleId],
                    [],
                );
            }
        }
    }

    private function permissionKeyByName(string $name): string
    {
        foreach ($this->fixtures['permissions'] as $permission) {
            if ($permission['name'] === $name) {
                return (string) $permission['key'];
            }
        }

        throw new \RuntimeException("Unknown permission `{$name}` in fixtures");
    }

    private function seedUsers(): void
    {
        $userModel = 'App\\Domain\\Identity\\Models\\User';

        foreach ($this->fixtures['users'] as $user) {
            $id = $this->id((string) $user['key']);

            $row = [
                'id' => $id,
                'name' => $user['name'],
                'email' => $user['email'],
                'locale' => $user['locale'],
                'email_verified_at' => $user['email_verified_at'] === null
                    ? null
                    : Carbon::parse((string) $user['email_verified_at'], 'UTC')->format('Y-m-d H:i:s'),
                'password' => password_hash((string) $user['password'], PASSWORD_BCRYPT, ['cost' => 4]),
                'remember_token' => null,
                'two_factor_secret' => null,
                'two_factor_confirmed_at' => null,
                'deleted_at' => null,
                ...$this->now(),
            ];

            if (Schema::hasColumn('users', 'external_id')) {
                $row['external_id'] = $user['external_id'];
            }

            DB::table('users')->updateOrInsert(['email' => $user['email']], $row);

            DB::table('model_has_roles')->updateOrInsert(
                [
                    'role_id' => $this->id((string) $user['role']),
                    'model_type' => $userModel,
                    'model_id' => $id,
                ],
                [],
            );
        }
    }

    private function seedMenus(): void
    {
        $pending = $this->fixtures['menus'];

        while ($pending !== []) {
            $deferred = [];

            foreach ($pending as $menu) {
                $parentKey = $menu['parent'] ?? null;
                $parentId = null;

                if ($parentKey !== null) {
                    $parentId = $this->id((string) $parentKey);

                    if (! DB::table('menus')->where('id', $parentId)->exists()) {
                        $deferred[] = $menu;

                        continue;
                    }
                }

                DB::table('menus')->updateOrInsert(
                    ['id' => $this->id((string) $menu['key'])],
                    [
                        'parent_id' => $parentId,
                        'layout' => $menu['layout'],
                        'icon' => $menu['icon'],
                        'route' => $menu['route'],
                        'hash' => substr(hash('sha256', (string) json_encode($menu['name'])), 0, 64),
                        'name' => json_encode($menu['name'], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE),
                        'description' => json_encode($menu['description'], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE),
                        'type' => $menu['type'],
                        'order' => $menu['order'],
                        'audience' => $menu['audience'],
                        'deleted_at' => null,
                        ...$this->now(),
                    ],
                );

                foreach ($menu['roles'] as $roleKey) {
                    DB::table('menu_roles')->updateOrInsert(
                        [
                            'menu_id' => $this->id((string) $menu['key']),
                            'role_id' => $this->id((string) $roleKey),
                        ],
                        [],
                    );
                }
            }

            if (count($deferred) === count($pending)) {
                throw new \RuntimeException('Menu fixtures have a cycle or a missing parent');
            }

            $pending = $deferred;
        }
    }

    /**
     * Canonical dump of the tables this seeder owns: fixture keys replace ids so
     * two databases can be compared without knowing either id scheme.
     *
     * @return array<string, list<array<string, mixed>>>
     */
    public function dump(): array
    {
        $inverse = array_flip($this->ids);
        $out = [];

        $tables = [
            'roles' => ['id', 'name', 'guard_name', 'domain_kind', 'level'],
            'permissions' => ['id', 'name', 'guard_name', 'domain_kind'],
            'role_has_permissions' => ['permission_id', 'role_id'],
            'users' => ['id', 'name', 'email', 'locale', 'email_verified_at'],
            'model_has_roles' => ['role_id', 'model_type', 'model_id'],
            'menus' => ['id', 'parent_id', 'layout', 'type', 'order', 'audience', 'route', 'icon'],
            'menu_roles' => ['menu_id', 'role_id'],
            'services' => ['id', 'code', 'name', 'description', 'billing_interval', 'fulfillment_target', 'entitlement', 'plan_kind', 'storage_bytes', 'status'],
            'service_prices' => ['id', 'service_id', 'currency', 'amount'],
        ];

        foreach ($tables as $table => $columns) {
            $rows = DB::table($table)->orderBy($columns[0])->get($columns);
            $out[$table] = array_map(
                static function (object $row) use ($inverse): array {
                    $values = (array) $row;

                    foreach ($values as $column => $value) {
                        if (is_string($value) && isset($inverse[$value])) {
                            $values[$column] = '<'.$inverse[$value].'>';
                        }
                    }

                    return $values;
                },
                $rows->all(),
            );
        }

        return $out;
    }
}

if (PHP_SAPI === 'cli' && realpath((string) ($_SERVER['SCRIPT_FILENAME'] ?? '')) === __FILE__) {
    $app = null;
    $fresh = false;
    $dump = false;

    foreach (array_slice((array) $_SERVER['argv'], 1) as $arg) {
        if (str_starts_with($arg, '--app=')) {
            $app = substr($arg, 6);
        }
        $fresh = $fresh || $arg === '--fresh';
        $dump = $dump || $arg === '--dump';
    }

    $app ??= getenv('CORED_PHP_APP') ?: dirname(__DIR__, 4).'/cored-backend';
    $bootstrap = $app.'/bootstrap/app.php';

    if (! is_file($bootstrap)) {
        fwrite(STDERR, "PHP application not found at {$app}; pass --app=<path>\n");
        exit(1);
    }

    require $app.'/vendor/autoload.php';

    /** @var \Illuminate\Foundation\Application $application */
    $application = require $bootstrap;
    $application->make(Kernel::class)->bootstrap();

    if ($fresh) {
        $application->make(Kernel::class)->call('migrate:fresh', ['--force' => true]);
    }

    $seeder = new DeterministicSeeder(__DIR__.'/fixtures.json');
    $seeder->run();

    if ($dump) {
        echo json_encode($seeder->dump(), JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRETTY_PRINT)."\n";
    }
}
