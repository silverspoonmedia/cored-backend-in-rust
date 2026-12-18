<?php
$app = $argv[1] ?? __DIR__;
require $app.'/vendor/autoload.php';
$application = require $app.'/bootstrap/app.php';
$kernel = $application->make(Illuminate\Contracts\Console\Kernel::class);
$kernel->bootstrap();
$cache = [];
foreach (['en', 'id'] as $locale) {
    app()->setLocale($locale);
    echo $locale.": ".trans_choice('validation.min.string', 1, ['attribute' => 'email'])."\n";
    echo $locale.": ".trans_choice('validation.min.string', 3, ['attribute' => 'email'])."\n";
    echo $locale.": ".trans_choice('(and :count more error)|(and :count more errors)', 2, ['count' => 2])."\n";
    echo $locale.": ".trans_choice('(and :count more error)|(and :count more errors)', 1, ['count' => 1])."\n";
}
