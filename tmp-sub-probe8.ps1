$t = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$h = @{ "X-SPA-Origin"="1"; "Authorization"="Bearer $t"; "Accept"="application/json" }
function Post($b) {
  "### POST $b"
  try { $r = Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions" -Method POST -Headers $h -ContentType "application/json" -Body $b -UseBasicParsing; "STATUS $($r.StatusCode)"; $r.Content } catch {
    "STATUS $($_.Exception.Response.StatusCode.value__)"; $sr = New-Object System.IO.StreamReader($_.Exception.Response.GetResponseStream()); $sr.ReadToEnd() }
  "-----"
}
Post '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"hourly","amount":1,"currency":"IDR"}'
Post '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":1.50,"currency":"IDR","status":"active","auto_renew":false,"subscriber_phone":"","plan_description":"","metadata":{"x":1},"trial_ends_at":"2026-03-01 10:00:00","started_at":"2026-02-01","expires_at":"2026-04-01T10:00:00Z"}'
Post '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":-1,"currency":"IDR"}'
Post '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1abc","currency":"IDR"}'
Post '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":1,"currency":"IDR","payment_gateway_id":"019b76da-3b39-77b1-aaa2-40e51ab1f388"}'
