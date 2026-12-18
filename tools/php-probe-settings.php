<?php
// Temporary oracle probe: what PHP answers for the settings form's rules.
$repo = getenv('CORED_PHP_APP') ?: 'C:/laragon/www/cored-backend';
require $repo . '/vendor/autoload.php';
$app = require $repo . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

foreach (['en', 'id'] as $locale) {
    app()->setLocale($locale);
    echo "== {$locale}\n";
    $validator = Validator::make(
        [
            'platform_jwt_ttl' => 'abc',
            'platform_mail_from_name' => str_repeat('x', 260),
            'platform_notifications_delivery' => 'nope',
            'platform_hcaptcha_enabled' => 'zzz',
            'platform_errorlog_enabled' => ['x'],
        ],
        [
            'platform_jwt_ttl' => ['sometimes', 'integer'],
            'platform_mail_from_name' => ['sometimes', 'string', 'max:255'],
            'platform_notifications_delivery' => ['sometimes', 'string', Illuminate\Validation\Rule::in(['polling', 'realtime'])],
            'platform_hcaptcha_enabled' => ['sometimes', 'boolean'],
            'platform_errorlog_enabled' => ['sometimes', 'boolean'],
        ]
    );

    echo json_encode($validator->errors()->toArray(), JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE), "\n";
    echo 'first: ' . $validator->errors()->first() . "\n";
    echo 'summary: ' . ($validator->errors()->count() > 1 ? $validator->errors()->first() . ' (and ' . ($validator->errors()->count() - 1) . ' more ' . ($validator->errors()->count() - 1 === 1 ? 'error' : 'errors') . ')' : $validator->errors()->first()) . "\n";
    echo 'numeric: ' . __('validation.numeric') . "\n";
    echo 'array: ' . __('validation.array') . "\n";
}
