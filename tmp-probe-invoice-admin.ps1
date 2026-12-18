$a=(Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$paths = @('/api/v1/invoices?per_page=0','/api/v1/invoices?display_mode=full','/api/v1/invoices/export?status=nope','/api/v1/invoices/export?paid_from=2026-02-01&paid_to=2026-01-01','/api/v1/payments/income?per_page=0','/api/v1/payments/income?gateway=stripe','/api/v1/payments/income?from=2026-02-01&to=2026-01-01','/api/v1/invoices/export?status=paid','/api/v1/invoices/export?paid_from=2026-01-02&paid_to=2026-01-05','/api/v1/payments/income?from=2026-01-01&to=2026-01-02','/api/v1/payments/income/invoices?per_page=1&page=2')
foreach ($p in $paths) {
  $code = curl.exe -s -o tmp-body.json -w "%{http_code}" -H "X-SPA-Origin: 1" -H "Accept: application/json" -H "X-SPA-Locale: en" -H "Authorization: Bearer $a" "http://127.0.0.1:8000$p"
  $body = (Get-Content tmp-body.json -Raw)
  if ($body -and $body.Length -gt 400) { $body = $body.Substring(0,400) }
  Write-Output "== $p -> $code"
  Write-Output $body
}
Write-Output "== export headers"
curl.exe -s -D - -o tmp-export.csv -H "X-SPA-Origin: 1" -H "Accept: application/json" -H "Authorization: Bearer $a" "http://127.0.0.1:8000/api/v1/invoices/export?status=paid" | Select-Object -First 15
