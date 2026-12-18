<?php

// Mint the parity credentials the differential runner injects
// (`tools/parity/fixtures/{admin,user}.jwt`), so a live run never fails on an expired token.
//
//   php tools/parity/make-fixtures.php [--app=C:\laragon\www\cored-backend]

$appPath = getenv('CORED_PHP_APP') ?: 'C:\laragon\www\cored-backend';

foreach ($argv as $argument) {
    if (str_starts_with($argument, '--app=')) {
        $appPath = substr($argument, 6);
    }
}

require $appPath.'/vendor/autoload.php';

$app = require $appPath.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$class = App\Domain\Identity\Models\User::class;

foreach (['admin' => 'admin@example.com', 'user' => 'user@example.com'] as $name => $email) {
    $user = $class::query()->where('email', $email)->firstOrFail();

    file_put_contents(__DIR__.'/fixtures/'.$name.'.jwt', auth('api')->login($user));
    echo $name, " refreshed\n";
}
