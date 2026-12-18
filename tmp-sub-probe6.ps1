param([string]$Base = 'http://127.0.0.1:8000')
$admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()

function Call($method, $path, $body, $locale) {
    $h = @{ 'X-SPA-Origin' = '1'; 'Accept' = 'application/json'; 'Authorization' = "Bearer $admin" }
    if ($locale) { $h['X-SPA-Locale'] = $locale }
    $args = @{ Uri = "$Base$path"; Method = $method; Headers = $h; UseBasicParsing = $true; ContentType = 'application/json' }
    if ($body -ne $null) { $args['Body'] = $body }
    try {
        $r = Invoke-WebRequest @args
        "### $method $path [$locale]`n-> $($r.StatusCode)`n$($r.Content)`n"
    } catch {
        $resp = $_.Exception.Response
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
        "### $method $path [$locale]`n-> $([int]$resp.StatusCode)`n$($sr.ReadToEnd())`n"
    }
}

$base = '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1","currency":"IDR"}'

Call POST '/api/v1/subscriptions' $base.Replace('"billing_cycle":"monthly"', '"billing_cycle":""') $null
Call POST '/api/v1/subscriptions' $base.Replace('"amount":"1"', '"amount":""') $null
Call POST '/api/v1/subscriptions' $base.Replace('"subscriber_name":"A"', '"subscriber_name":""') 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"billing_cycle":"monthly"', '"billing_cycle":"hourly"') 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"amount":"1"', '"amount":-1') 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"currency":"IDR"', '"currency":"IDRX"') 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"subscriber_email":"a@example.com"', '"subscriber_email":"nope"') 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"subscriber_email":"a@example.com"', '"subscriber_email":42') 'id'
Call POST '/api/v1/subscriptions' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1","payment_gateway_id":"019b76da-3b39-77b1-aaa2-40e51ab1f388"}' 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"amount":"1"', '"amount":"1","metadata":"x"') 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"amount":"1"', '"amount":"1","auto_renew":"yes"') 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"amount":"1"', '"amount":"1","started_at":"nope"') 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"amount":"1"', '"amount":"1","subscriber_phone":"123456789012345678901234567890123"') 'id'
Call POST '/api/v1/subscriptions' $base.Replace('"amount":"1"', '"amount":"1","subscriber_name":"' + ('x' * 256) + '"') 'id'
Call GET '/api/v1/subscriptions?per_page=abc' $null 'id'
Call GET '/api/v1/subscriptions?search=' + ('x' * 256) $null 'id'
Call GET '/api/v1/subscriptions?display_mode=full' $null 'id'
