$u=(Get-Content tools/parity/fixtures/user.jwt -Raw).Trim()
$paths = @('/api/v1/invoices','/api/v1/invoices/export','/api/v1/payments/income','/api/v1/payments/income/invoices','/api/v1/invoices/019b76da-3b39-77b1-aaa2-40e51ab1f388','/api/v1/invoices/abc','/api/v1/invoices?per_page=0','/api/v1/invoices?display_mode=full','/api/v1/invoices/export?status=nope','/api/v1/invoices/export?paid_from=2026-02-01&paid_to=2026-01-01','/api/v1/payments/income?per_page=0','/api/v1/payments/income?gateway=stripe')
foreach ($p in $paths) {
  $code = curl.exe -s -o tmp-body.json -w "%{http_code}" -H "X-SPA-Origin: 1" -H "Accept: application/json" -H "X-SPA-Locale: en" -H "Authorization: Bearer $u" "http://127.0.0.1:8000$p"
  $body = (Get-Content tmp-body.json -Raw)
  if ($body -and $body.Length -gt 300) { $body = $body.Substring(0,300) }
  Write-Output "== $p -> $code"
  Write-Output $body
}
