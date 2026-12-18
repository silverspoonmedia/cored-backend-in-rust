<?php
// Temporary oracle probe: does Laravel resolve a nested `validation.*` key?
$repo = getenv('CORED_PHP_APP') ?: 'C:/laragon/www/cored-backend';
require $repo . '/vendor/autoload.php';
$app = require $repo . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$keys = [
    'validation.max.string',
    'validation.min.string',
    'validation.boolean',
    'validation.integer',
    'validation.numeric',
    'validation.string',
    'validation.array',
    'validation.in',
    'validation.required',
];

foreach (['en', 'id'] as $locale) {
    app()->setLocale($locale);
    echo "== {$locale}\n";
    foreach ($keys as $key) {
        echo $key . ' => ' . var_export(__($key, ['attribute' => 'platform jwt ttl']), true) . "\n";
    }
    echo 'attributes[platform_jwt_ttl] => ' . var_export(__('validation.attributes.platform_jwt_ttl'), true) . "\n";
    echo 'attributes[user_id] => ' . var_export(__('validation.attributes.user_id'), true) . "\n";
}
