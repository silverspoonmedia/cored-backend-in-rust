<?php

require __DIR__ . '/../cored-backend/vendor/autoload.php';

$app = require __DIR__ . '/../cored-backend/bootstrap/app.php';
$kernel = $app->make(Illuminate\Contracts\Console\Kernel::class);
$kernel->bootstrap();

foreach (App\Support\Settings\SettingRegistry::definitions() as $key => $definition) {
    echo $key . ' => ' . json_encode(config($definition['config'])) . PHP_EOL;
}
