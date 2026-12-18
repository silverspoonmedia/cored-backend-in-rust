mysql -h 127.0.0.1 -u root -N -e "select table_name from information_schema.tables where table_schema='cored_rust_1';" 2>&1
Write-Output "--- cored_rust_1 migrations:"
mysql -h 127.0.0.1 -u root -e "select count(*) from cored_rust_1.migrations;" 2>&1
