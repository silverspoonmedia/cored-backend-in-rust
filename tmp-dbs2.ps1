foreach ($db in @("cored_rust","cored_rust_1","cored_rust_2","cored_rust_schema","cored_rust_schema_4")) {
  $out = mysql -h 127.0.0.1 -u root -N -e "select count(*) from $db.migrations;" 2>&1
  Write-Output "$db migrations=$out"
}
Write-Output "---users row:"
mysql -h 127.0.0.1 -u root -N -e "select count(*) from cored_rust.users;" 2>&1
Write-Output "---settings table exists anywhere:"
mysql -h 127.0.0.1 -u root -N -e "select table_schema, table_name from information_schema.tables where table_name='system_settings';" 2>&1
