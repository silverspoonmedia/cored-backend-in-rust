<?php
// Temporary oracle probe: the exact ValidationException summary text per locale.
$repo = getenv('CORED_PHP_APP') ?: 'C:/laragon/www/cored-backend';
require $repo . '/vendor/autoload.php';
$app = require $repo . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$rules = [
    'a' => ['sometimes', 'integer'],
    'b' => ['sometimes', 'boolean'],
    'c' => ['sometimes', 'string', 'max:255'],
];

foreach (['en', 'id'] as $locale) {
    app()->setLocale($locale);
    foreach ([[], ['a' => 'x'], ['a' => 'x', 'b' => 'x'], ['a' => 'x', 'b' => 'x', 'c' => ['x']]] as $payload) {
        $validator = Validator::make($payload, $rules);
        try {
            $validator->validate();
            echo "[{$locale}] no error\n";
        } catch (Illuminate\Validation\ValidationException $exception) {
            echo "[{$locale}] message=" . $exception->getMessage() . "\n";
        }
    }
    echo "[{$locale}] summary.singular=" . __('validation.summary.singular') . "\n";
    echo "[{$locale}] summary.plural(3)=" . trans_choice('validation.summary.plural', 3) . "\n";
    echo "[{$locale}] raw key=(" . __('validation.summary.errors', ['count' => 3]) . ")\n";
}
