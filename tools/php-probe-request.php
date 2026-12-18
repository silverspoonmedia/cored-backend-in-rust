<?php
// Temporary oracle probe: integer predicate edges, and what an empty PUT body yields.
$cases = ['0', '00', '0120', '-0', '+0', '  ', '1 ', ' 1', '1e3', '0x10', '1.0', '9999999999999999999999'];
foreach ($cases as $value) {
    echo 'int ' . var_export($value, true) . ' => ' . var_export(filter_var($value, FILTER_VALIDATE_INT), true) . "\n";
}

$json = Illuminate\Http\Request::create(
    '/api/v1/admin/settings/platform',
    'PUT',
    [],
    [],
    [],
    ['CONTENT_TYPE' => 'application/json', 'HTTP_ACCEPT' => 'application/json'],
    ''
);
echo 'empty body all() => ' . json_encode($json->all()) . "\n";

$garbage = Illuminate\Http\Request::create(
    '/api/v1/admin/settings/platform',
    'PUT',
    [],
    [],
    [],
    ['CONTENT_TYPE' => 'application/json', 'HTTP_ACCEPT' => 'application/json'],
    '{not json'
);
try {
    echo 'garbage all() => ' . json_encode($garbage->all()) . "\n";
} catch (Throwable $exception) {
    echo 'garbage threw => ' . get_class($exception) . ': ' . $exception->getMessage() . "\n";
}

$form = Illuminate\Http\Request::create(
    '/api/v1/admin/settings/platform',
    'PUT',
    ['platform_jwt_ttl' => '600'],
    [],
    [],
    ['CONTENT_TYPE' => 'application/x-www-form-urlencoded'],
    'platform_notifications_delivery=polling'
);
echo 'form all() => ' . json_encode($form->all()) . "\n";
