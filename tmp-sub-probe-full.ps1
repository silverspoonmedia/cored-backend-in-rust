$admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$user = (Get-Content tools/parity/fixtures/user.jwt -Raw).Trim()
function Call($method, $uri, $token, $body) {
  $h = @{ "X-SPA-Origin"="1"; "Accept"="application/json" }
  if ($token) { $h["Authorization"] = "Bearer $token" }
  $args = @{ Uri = "http://127.0.0.1:8000$uri"; Method = $method; Headers = $h; UseBasicParsing = $true }
  if ($body -ne $null) { $args["ContentType"] = "application/json"; $args["Body"] = $body }
  try {
    $r = Invoke-WebRequest @args
    return "STATUS $($r.StatusCode)`n$($r.Content)"
  } catch {
    $code = $_.Exception.Response.StatusCode.value__
    $sr = New-Object System.IO.StreamReader($_.Exception.Response.GetResponseStream())
    return "STATUS $code`n$($sr.ReadToEnd())"
  }
}
$out = @()
$out += "### store empty"; $out += Call "POST" "/api/v1/subscriptions" $admin '{}'
$out += "### store bad types"; $out += Call "POST" "/api/v1/subscriptions" $admin '{"subscriber_name":123,"subscriber_email":42,"plan_name":true,"billing_cycle":"hourly","amount":"abc","currency":"IDRX","status":"bogus","auto_renew":"yes","payment_gateway_id":"nope","metadata":"str","trial_ends_at":"notadate"}'
$out += "### store bad gateway uuid"; $out += Call "POST" "/api/v1/subscriptions" $admin '{"subscriber_name":"A","subscriber_email":"a@b.co","plan_name":"P","billing_cycle":"monthly","amount":1,"payment_gateway_id":"019b76da-3b39-77b1-aaa2-40e51ab1f388"}'
$out += "### update empty"; $out += Call "PUT" "/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" $admin '{}'
$out += "### update bad"; $out += Call "PUT" "/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" $admin '{"subscriber_name":123,"billing_cycle":"hourly","amount":-1,"currency":"IDRXX","status":"bogus","auto_renew":"yes","trial_ends_at":"notadate","metadata":"x","subscriber_phone":1234567890123456789012345678901234}'
$out += "### index noauth"; $out += Call "GET" "/api/v1/subscriptions" $null $null
$out += "### index user"; $out += Call "GET" "/api/v1/subscriptions" $user $null
$out += "### index admin"; $out += Call "GET" "/api/v1/subscriptions" $admin $null
$out += "### index paged"; $out += Call "GET" "/api/v1/subscriptions?page=1&per_page=2" $admin $null
$out += "### index display bad"; $out += Call "GET" "/api/v1/subscriptions?display_mode=full" $admin $null
$out += "### show abc"; $out += Call "GET" "/api/v1/subscriptions/abc" $null $null
$out += "### show unknown"; $out += Call "GET" "/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" $null $null
$out += "### show user unknown"; $out += Call "GET" "/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" $user $null
$out += "### destroy unknown"; $out += Call "DELETE" "/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" $admin $null
$out += "### destroy user unknown"; $out += Call "DELETE" "/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388" $user $null
$out += "### store user"; $out += Call "POST" "/api/v1/subscriptions" $user '{"subscriber_name":"A","subscriber_email":"a@b.co","plan_name":"P","billing_cycle":"monthly","amount":1}'
$out -join "`n" | Out-File -Encoding utf8 tmp-sub-probe-full.txt
