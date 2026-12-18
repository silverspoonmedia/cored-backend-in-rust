$admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$id = "01a27775-4fc3-7a35-ba08-8b59ea197be5"
function Patch($email) {
  $body = @{ subscriber_email = $email } | ConvertTo-Json -Compress
  $h = @{ "X-SPA-Origin" = "1"; "Accept" = "application/json"; "Authorization" = "Bearer $admin" }
  try {
    $r = Invoke-WebRequest -Uri "http://127.0.0.1:8000/api/v1/subscriptions/$id" -Method PATCH -Headers $h -ContentType "application/json" -Body $body -UseBasicParsing
    return "$email => $($r.StatusCode) OK"
  } catch {
    $code = $_.Exception.Response.StatusCode.value__
    $sr = New-Object System.IO.StreamReader($_.Exception.Response.GetResponseStream())
    return "$email => $code $($sr.ReadToEnd())"
  }
}
$candidates = @('a@b','user@localhost','a@[127.0.0.1]','"a b"@c.co','plainaddress','a@b..c','.a@b.c','a@-b.c','a@b_c.d','a@b.c ','a b@c.d','a@b.c#d','a@1.2.3.4')
$out = foreach ($c in $candidates) { Patch $c }
$out -join "`n" | Out-File -Encoding utf8 tmp-email-probe.txt
Get-Content tmp-email-probe.txt
