param([string]$Db = "cored_rust_schema")
$q = "select table_name from information_schema.tables where table_schema='$Db' order by table_name;"
mysql -uroot -N -e $q 2>&1
