$t = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$u = (Get-Content tools/parity/fixtures/user.jwt -Raw).Trim()
$h = @{ "X-SPA-Origin"="1"; "Authorization"="Bearer $t"; "Accept"="application/json" }
$hu = @{ "X-SPA-Origin"="1"; "Authorization"="Bearer $u"; "Accept"="application/json" }
function Show($label, $scriptblock) {
  "### $label"
  try { $r = & $scriptblock; "STATUS $($r.StatusCode)"; $r.Content } catch {
    "STATUS $($_.Exception.Response.StatusCode.value__)"
    $sr = New-Object System.IO.StreamReader($_.Exception.Response.GetResponseStream()); $sr.ReadToEnd()
  }
  "-----"
}
$list = Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions" -Headers $h -UseBasicParsing
$rows = ($list.Content | ConvertFrom-Json).data
$noinv = $rows | Where-Object { $_.subscriber_name -eq "NoInvoice" } | Select-Object -First 1
"probe id = $($noinv.id) inv=$($noinv.invoice)"
Show "show no-invoice row" { Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions/$($noinv.id)" -Headers $h -UseBasicParsing }
Show "guest PUT unknown uuid" { Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" -Method PUT -Headers @{ "X-SPA-Origin"="1"; "Accept"="application/json" } -ContentType "application/json" -Body '{}' -UseBasicParsing }
Show "admin PUT unknown uuid" { Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" -Method PUT -Headers $h -ContentType "application/json" -Body '{}' -UseBasicParsing }
Show "admin PUT non-uuid" { Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions/abc" -Method PUT -Headers $h -ContentType "application/json" -Body '{}' -UseBasicParsing }
Show "guest DELETE unknown uuid" { Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" -Method DELETE -Headers @{ "X-SPA-Origin"="1"; "Accept"="application/json" } -UseBasicParsing }
Show "user DELETE existing" { Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions/$($noinv.id)" -Method DELETE -Headers $hu -UseBasicParsing }
Show "user PATCH unknown uuid" { Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" -Method PATCH -Headers $hu -ContentType "application/json" -Body '{}' -UseBasicParsing }
