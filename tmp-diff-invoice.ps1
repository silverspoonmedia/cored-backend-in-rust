$a = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$u = (Get-Content tools/parity/fixtures/user.jwt -Raw).Trim()

$paths = @(
  '/api/v1/invoices',
  '/api/v1/invoices?page=1',
  '/api/v1/invoices?per_page=1&page=2',
  '/api/v1/invoices/export',
  '/api/v1/invoices/export?status=paid',
  '/api/v1/invoices/export?paid_from=2026-01-02&paid_to=2026-01-05',
  '/api/v1/payments/income',
  '/api/v1/payments/income?basis=withdrawable_at',
  '/api/v1/payments/income?from=2025-01-01&to=2026-12-31',
  '/api/v1/payments/income?gateway=midtrans',
  '/api/v1/payments/income/invoices',
  '/api/v1/payments/income/invoices?per_page=1&page=2'
)

foreach ($p in $paths) {
  $php = curl.exe -s -H "X-SPA-Origin: 1" -H "Accept: application/json" -H "Authorization: Bearer $a" "http://127.0.0.1:8000$p"
  $rust = curl.exe -s -H "X-SPA-Origin: 1" -H "Accept: application/json" -H "Authorization: Bearer $a" "http://127.0.0.1:8001$p"
  if ($php -eq $rust) { Write-Output "SAME $p"; continue }
  Write-Output "DIFF $p"
  $pl = $php.Length; $rl = $rust.Length
  Write-Output "  php len=$pl rust len=$rl"
  $i = 0
  while ($i -lt [Math]::Min($pl, $rl) -and $php[$i] -eq $rust[$i]) { $i++ }
  $start = [Math]::Max(0, $i - 80)
  Write-Output ("  php@$i : " + $php.Substring($start, [Math]::Min(240, $pl - $start)))
  Write-Output ("  rst@$i : " + $rust.Substring($start, [Math]::Min(240, $rl - $start)))
}
