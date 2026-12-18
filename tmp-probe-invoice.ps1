$admin = 'eyJ0eXAiOiJKV1QiLCJhbGciOiJIUzI1NiJ9.eyJpc3MiOiJodHRwOi8vY29yZWQtYmFja2VuZC50ZXN0IiwiaWF0IjoxNzk3MjY0Mjg2LCJleHAiOjE3OTcyNzg2ODYsIm5iZiI6MTc5NzI2NDI4NiwianRpIjoibldmRFRtVENoOWFqdUVCWSIsInN1YiI6IjAxYTI2ZWYyLTEwMTMtN2VkOS1iMGI5LTU1ZWY5MWMyOTRjYSIsInBydiI6IjlmMTU5NjE5NDJjZmJjMmVjNGQwN2Y1ZDY0Yjc2YzI0MzBkYTUyZjMifQ.9TlQTMu-OSNHvzOaSe9WQu-rSXHm3rIyH-dX2Qw_mkE'
$user = 'eyJ0eXAiOiJKV1QiLCJhbGciOiJIUzI1NiJ9.eyJpc3MiOiJodHRwOi8vY29yZWQtYmFja2VuZC50ZXN0IiwiaWF0IjoxNzk3MjY0Mjg2LCJleHAiOjE3OTcyNzg2ODYsIm5iZiI6MTc5NzI2NDI4NiwianRpIjoiYkJrNFZJeUtqOEIzVlBVMiIsInN1YiI6IjAxYTI2ZWYyLTEzMTUtN2E0ZC04ZWJkLTQwMDQ1YjI0NDc0YSIsInBydiI6IjlmMTU5NjE5NDJjZmJjMmVjNGQwN2Y1ZDY0Yjc2YzI0MzBkYTUyZjMifQ.sOKNp0uR6QRA1gN79OumD6c-arhuJ2TTszT-2C1KJNs'

$cases = @(
  @('GET', '/api/v1/invoices', $null),
  @('GET', '/api/v1/invoices?page=1', $null),
  @('GET', '/api/v1/invoices?display_mode=query', $null),
  @('GET', '/api/v1/invoices/export', $null),
  @('GET', '/api/v1/invoices/export?status=nope', $null),
  @('GET', '/api/v1/invoices/019b76da-3b39-77b1-aaa2-40e51ab1f388', $null),
  @('GET', '/api/v1/invoices/abc', $null),
  @('GET', '/api/v1/payments/income', $null),
  @('GET', '/api/v1/payments/income?gateway=stripe', $null),
  @('GET', '/api/v1/payments/income/invoices', $null),
  @('GET', '/api/v1/payments/income/invoices?page=2', $null)
)

foreach ($c in $cases) {
  foreach ($who in @(@('admin', $admin), @('user', $user), @('anontok', 'expired-token'), @('guest', $null))) {
    $headers = @{ 'X-SPA-Origin' = '1'; 'Accept' = 'application/json' }
    if ($who[1]) { $headers['Authorization'] = "Bearer $($who[1])" }
    try {
      $r = Invoke-WebRequest -Uri "http://127.0.0.1:8000$($c[1])" -Method $c[0] -Headers $headers -UseBasicParsing -TimeoutSec 20 -ErrorAction Stop
      $status = [int]$r.StatusCode
      $body = $r.Content
      $ct = $r.Headers['Content-Type']
      $cd = $r.Headers['Content-Disposition']
    } catch {
      $resp = $_.Exception.Response
      if ($resp) {
        $status = [int]$resp.StatusCode
        $reader = New-Object System.IO.StreamReader($resp.GetResponseStream())
        $body = $reader.ReadToEnd()
        $ct = $resp.Headers['Content-Type']
        $cd = $resp.Headers['Content-Disposition']
      } else { $status = 'ERR'; $body = $_.Exception.Message; $ct = ''; $cd = '' }
    }
    $snippet = if ($body.Length -gt 300) { $body.Substring(0, 300) } else { $body }
    Write-Output ("{0} {1} [{2}] => {3} ct={4} cd={5}`n    {6}" -f $c[0], $c[1], $who[0], $status, $ct, $cd, ($snippet -replace "`r?`n", ' '))
  }
}
