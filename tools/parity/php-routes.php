<?php

// Dump the oracle's versioned routes in the order they were registered.
//
// Usage: php tools/parity/php-routes.php [<php app path>]
//
// The app path defaults to the sibling `cored-backend` checkout that serves the
// parity oracle on :8000.

$app = $argv[1] ?? getenv('CORED_PHP_APP') ?: dirname(__DIR__, 3).'/cored-backend';

require $app.'/vendor/autoload.php';

$application = require $app.'/bootstrap/app.php';
$kernel = $application->make(Illuminate\Contracts\Console\Kernel::class);
$kernel->bootstrap();

foreach (Illuminate\Support\Facades\Route::getRoutes() as $route) {
    if (! str_starts_with($route->uri(), 'api/v1')) {
        continue;
    }

    $methods = array_values(array_filter($route->methods(), fn (string $method) => $method !== 'HEAD'));

    echo json_encode([
        'method' => implode('|', $methods),
        'uri' => $route->uri(),
        'name' => $route->getName() ?? '',
        'action' => $route->getActionName(),
        'middleware' => $route->gatherMiddleware(),
    ], JSON_UNESCAPED_SLASHES)."\n";
}
