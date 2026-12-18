$admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$h = @{ "X-SPA-Origin"="1"; "Authorization"="Bearer $admin"; "Accept"="application/json" }
$r = Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions?per_page=1" -Headers $h -UseBasicParsing
$r.Content | Out-File -Encoding utf8 tmp-sub-list.json
$r2 = Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions" -Headers $h -UseBasicParsing
$r2.Content | Out-File -Encoding utf8 tmp-sub-list-flat.json
