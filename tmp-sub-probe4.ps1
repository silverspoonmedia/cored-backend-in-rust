param([string]$Base = 'http://127.0.0.1:8000')
$admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()

function Call($method, $path, $body) {
    $h = @{ 'X-SPA-Origin' = '1'; 'Accept' = 'application/json'; 'Authorization' = "Bearer $admin" }
    $args = @{ Uri = "$Base$path"; Method = $method; Headers = $h; UseBasicParsing = $true; ContentType = 'application/json'; TimeoutSec = 60 }
    if ($body -ne $null) { $args['Body'] = $body }
    try {
        $r = Invoke-WebRequest @args
        "### $body`n-> $($r.StatusCode)`n$(Short $r.Content)`n"
    } catch {
        $resp = $_.Exception.Response
        if ($resp -eq $null) { "### $body`n-> TRANSPORT $($_.Exception.Message)`n"; return }
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
        "### $body`n-> $([int]$resp.StatusCode)`n$(Short $sr.ReadToEnd())`n"
    }
}

function Short($text) {
    if ($text.Length -gt 400) { $text.Substring(0, 400) + '...' } else { $text }
}

function Merge($extra) {
    $o = '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1"}'
    return $o.TrimEnd('}') + ',' + $extra + '}'
}

Call POST '/api/v1/subscriptions' (Merge '"currency":""')
Call POST '/api/v1/subscriptions' (Merge '"subscriber_name":""')
Call POST '/api/v1/subscriptions' (Merge '"subscriber_name":123')
Call POST '/api/v1/subscriptions' (Merge '"subscriber_email":""')
Call POST '/api/v1/subscriptions' (Merge '"billing_cycle":""')
Call POST '/api/v1/subscriptions' (Merge '"amount":""')
Call POST '/api/v1/subscriptions' (Merge '"plan_name":null')
Call POST '/api/v1/subscriptions' (Merge '"status":""')
Call POST '/api/v1/subscriptions' (Merge '"metadata":{}')
Call POST '/api/v1/subscriptions' (Merge '"metadata":[]')
Call POST '/api/v1/subscriptions' (Merge '"auto_renew":1')
Call POST '/api/v1/subscriptions' (Merge '"auto_renew":2')
Call POST '/api/v1/subscriptions' (Merge '"trial_ends_at":""')
Call POST '/api/v1/subscriptions' (Merge '"subscriber_phone":""')
Call POST '/api/v1/subscriptions' (Merge '"subscriber_phone":12345')
Call POST '/api/v1/subscriptions' (Merge '"currency":"idr"')
Call POST '/api/v1/subscriptions' (Merge '"currency":"IDR","payment_gateway_id":"","metadata":{"a":1}')
