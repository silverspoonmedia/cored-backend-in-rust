foreach ($db in @("cored_rust","cored_rust_1","cored_rust_2","cored_rust_schema","cored_rust_schema_1","cored_rust_schema_2","cored_rust_schema_3","cored_rust_schema_4")) {
  $out = mysql -u root -N -e "select count(*) from information_schema.tables where table_schema='$db';" 2>&1
  Write-Output "$db tables=$out"
}
