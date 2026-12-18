<?php
// Temporary oracle probe: PHP's exact primitive rule predicates.
$integers = [1, 1.0, 1.5, '120', '0120', '-5', '+5', ' 120', '120 ', '1.0', 'abc', true, false, null, '', ['1']];
foreach ($integers as $value) {
    echo 'int ' . json_encode($value) . ' => ' . var_export(filter_var($value, FILTER_VALIDATE_INT), true) . "\n";
}
$numerics = [1, 1.5, '120', '0120', '-5.5', '1e3', ' 120', '120 ', 'abc', true, null, '', ['1']];
foreach ($numerics as $value) {
    echo 'num ' . json_encode($value) . ' => ' . var_export(is_numeric($value), true) . "\n";
}
$bools = [true, false, 0, 1, '0', '1', 'true', 'false', 'yes', 2, -1, '', null];
foreach ($bools as $value) {
    echo 'bool ' . json_encode($value) . ' => ' . var_export(in_array($value, [true, false, 0, 1, '0', '1'], true), true) . "\n";
}
echo 'size(null) ' . var_export(strlen((string) null), true) . "\n";
