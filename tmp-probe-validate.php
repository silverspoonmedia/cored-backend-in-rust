<?php
require 'C:/laragon/www/cored-backend/vendor/autoload.php';
$app = require 'C:/laragon/www/cored-backend/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$cases = [
    'integer' => [5.5, 'yes', '1,000', ' 0x1A ', '-5', '-5.0', '1e3', ' 62 ', '+63', '064', true, false, null, '', [], 62],
    'boolean' => [true, false, 0, 1, '0', '1', 'true', 'false', 'yes', 'on', null, [], 2],
    'numeric' => [true, false, 0, 1, '1', '1.5', 'abc', null, []],
    'string' => [true, false, 1, 1.5, null, [], 'abc'],
];

foreach ($cases as $rule => $values) {
    foreach ($values as $value) {
        $validator = Illuminate\Support\Facades\Validator::make(['x' => $value], ['x' => $rule]);
        $ok = $validator->passes() ? 'PASS' : 'FAIL: '.$validator->errors()->first('x');
        echo $rule.' '.json_encode($value).' => '.$ok."\n";
    }
}

// string rule + max:255
foreach ([str_repeat('a', 255), str_repeat('a', 256)] as $value) {
    $validator = Illuminate\Support\Facades\Validator::make(['x' => $value], ['x' => ['string', 'max:255']]);
    echo 'max255 len='.strlen($value).' => '.($validator->passes() ? 'PASS' : 'FAIL: '.$validator->errors()->first('x'))."\n";
}

foreach ([1, true, null, ['a'], 'a', 'x' . ''] as $value) {
    $validator = Illuminate\Support\Facades\Validator::make(['x' => $value], ['x' => ['string', Illuminate\Validation\Rule::in(['polling', 'realtime'])]]);
    echo 'in '.json_encode($value).' => '.($validator->passes() ? 'PASS' : 'FAIL: '.json_encode($validator->errors()->all()))."\n";
}

