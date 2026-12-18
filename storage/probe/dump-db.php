<?php

// Throwaway probe: migrate the PHP oracle into a scratch database so the PHP schema
// dumper can read it back without touching the oracle's working database.
$root = $argv[1];
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$base = config('database.connections.'.config('database.default'));
config(['database.connections.parity_root' => $base]);
config(['database.connections.parity_root.database' => 'information_schema']);
Illuminate\Support\Facades\DB::connection('parity_root')->statement('DROP DATABASE IF EXISTS `cored_parity_dump`');
Illuminate\Support\Facades\DB::connection('parity_root')->statement('CREATE DATABASE `cored_parity_dump`');

config(['database.connections.parity_dump' => $base]);
config(['database.connections.parity_dump.database' => 'cored_parity_dump']);
config(['database.default' => 'parity_dump']);
Illuminate\Support\Facades\DB::purge();

$kernel = $app->make(Illuminate\Contracts\Console\Kernel::class);
echo 'migrating into '.Illuminate\Support\Facades\DB::connection()->getDatabaseName()."\n";
echo 'migrate exit='.$kernel->call('migrate', ['--force' => true])."\n";
