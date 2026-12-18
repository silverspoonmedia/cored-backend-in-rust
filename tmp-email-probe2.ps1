$t = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$h = @{ "X-SPA-Origin"="1"; "Authorization"="Bearer $t"; "Accept"="application/json" }
$emails = @('a@b','a@b.c','user@localhost','a@127.0.0.1','"a b"@c.co','a.b@c.d','a..b@c.d','.a@b.c','a.@b.c','a@-b.co','a@b-.co','a@b_c.co','a@b.c.','a@.b.c','a+b@c.d','a@b.c(comment)','a<b@c.d','a@b,co','a@b.co ',' a@b.co','a@b.c.d.e','a@é.co','é@b.co','a@b..','a@b.c-','a#b@c.d','a@b.c3','a@3.b')
$out = @()
foreach ($e in $emails) {
  $json = @{ subscriber_name="P"; subscriber_email=$e; plan_name="B"; billing_cycle="weekly"; amount=1; currency="IDR" } | ConvertTo-Json -Compress
  try {
    $r = Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions" -Method POST -Headers $h -ContentType "application/json" -Body $json -UseBasicParsing
    $out += ("[{0}] => {1}" -f $e, $r.StatusCode)
  } catch {
    $code = $_.Exception.Response.StatusCode.value__
    $sr = New-Object System.IO.StreamReader($_.Exception.Response.GetResponseStream())
    $body = $sr.ReadToEnd()
    $out += ("[{0}] => {1} {2}" -f $e, $code, $body.Substring(0,[Math]::Min(90,$body.Length)))
  }
}
$out | Out-File -Encoding utf8 tmp-email-probe2.txt
$out
