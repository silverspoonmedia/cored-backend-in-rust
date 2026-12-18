$t = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$h = @{ "X-SPA-Origin"="1"; "Authorization"="Bearer $t"; "Accept"="application/json"; "X-SPA-Locale"="id" }
$body = '{"subscriber_name":"Ayu","subscriber_email":"ayu@example.com","plan_name":"Workspace Pro","billing_cycle":"monthly"}'
try {
  $r = Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions" -Method POST -Headers $h -ContentType "application/json" -Body $body -UseBasicParsing
  $r.Content
} catch {
  $sr = New-Object System.IO.StreamReader($_.Exception.Response.GetResponseStream())
  $sr.ReadToEnd()
}
