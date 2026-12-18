$t = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$h = @{ "X-SPA-Origin"="1"; "Authorization"="Bearer $t"; "Accept"="application/json" }
function Post($b) {
  "### POST $b"
  try { $r = Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions" -Method POST -Headers $h -ContentType "application/json" -Body $b -UseBasicParsing; "STATUS $($r.StatusCode)"; $r.Content.Substring(0,[Math]::Min(150,$r.Content.Length)) } catch {
    "STATUS $($_.Exception.Response.StatusCode.value__)"; $sr = New-Object System.IO.StreamReader($_.Exception.Response.GetResponseStream()); $sr.ReadToEnd() }
  "-----"
}
$base = '"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":1,"currency":"IDR"'
Post "{""subscriber_name"":""A"",""subscriber_email"":""a@example.com"",""plan_name"":""P"",""billing_cycle"":""monthly"",""amount"":1,""currency"":""IDR"",""payment_gateway_id"":null}"
Post "{""subscriber_name"":""A"",""subscriber_email"":""a@example.com"",""plan_name"":""P"",""billing_cycle"":""monthly"",""amount"":1,""currency"":""IDR"",""payment_gateway_id"":""abc""}"
Post "{""subscriber_name"":""A"",""subscriber_email"":""a@example.com"",""plan_name"":""P"",""billing_cycle"":""monthly"",""amount"":1,""currency"":""IDR"",""metadata"":""x""}"
Post "{""subscriber_name"":""A"",""subscriber_email"":""a@example.com"",""plan_name"":""P"",""billing_cycle"":""monthly"",""amount"":1,""currency"":""IDR"",""auto_renew"":""0""}"
Post "{""subscriber_name"":""A"",""subscriber_email"":""a@example.com"",""plan_name"":""P"",""billing_cycle"":""monthly"",""amount"":1,""currency"":""IDR"",""auto_renew"":""yes""}"
Post "{""subscriber_name"":""A"",""subscriber_email"":""a@example.com"",""plan_name"":""P"",""billing_cycle"":""monthly"",""amount"":1.999,""currency"":""IDR""}"
Post "{""subscriber_name"":""A"",""subscriber_email"":""a@example.com"",""plan_name"":""P"",""billing_cycle"":""monthly"",""amount"":true,""currency"":""IDR""}"
