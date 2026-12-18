<?php
// Temporary oracle probe: the exact per-field messages for odd settings payloads.
$repo = getenv('CORED_PHP_APP') ?: 'C:/laragon/www/cored-backend';
require $repo . '/vendor/autoload.php';
$app = require $repo . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$rules = [
    'platform_jwt_ttl' => ['sometimes', 'integer'],
    'platform_notifications_delivery' => ['sometimes', 'string', Illuminate\Validation\Rule::in(['polling', 'realtime'])],
    'platform_mail_from_name' => ['sometimes', 'string', 'max:255'],
    'platform_hcaptcha_enabled' => ['sometimes', 'boolean'],
];

$cases = [
    'int for delivery' => ['platform_notifications_delivery' => 1],
    'array for ttl' => ['platform_jwt_ttl' => ['x']],
    'array for delivery' => ['platform_notifications_delivery' => ['polling']],
    'float for ttl' => ['platform_jwt_ttl' => 1.5],
    'numeric string ttl' => ['platform_jwt_ttl' => '120'],
    'bool string' => ['platform_hcaptcha_enabled' => 'yes'],
    'bool number' => ['platform_hcaptcha_enabled' => 1],
    'null' => ['platform_jwt_ttl' => null],
    'empty string' => ['platform_jwt_ttl' => ''],
    'long name array' => ['platform_mail_from_name' => ['x']],
    'delivery uppercase' => ['platform_notifications_delivery' => 'POLLING'],
];

foreach ($cases as $label => $payload) {
    foreach (['en', 'id'] as $locale) {
        app()->setLocale($locale);
        $validator = Validator::make($payload, $rules);
        echo "{$label} [{$locale}]: " . json_encode($validator->errors()->toArray(), JSON_UNESCAPED_UNICODE) . "\n";
    }
}
