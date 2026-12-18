<?php

require 'C:/laragon/www/cored-backend/vendor/autoload.php';
$app = require 'C:/laragon/www/cored-backend/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$id = $argv[1];
$count = App\Domain\PaymentGateway\Models\Invoice::query()->where('invoiceable_id', $id)->delete();
echo 'deleted ', $count, PHP_EOL;
