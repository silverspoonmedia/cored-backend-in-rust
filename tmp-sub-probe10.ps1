$ErrorActionPreference = 'Continue'
$base = 'http://127.0.0.1:8000'
$admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$script:last = $null

function Call($method, $path, $body) {
    $h = @{ 'X-SPA-Origin' = '1'; 'Accept' = 'application/json'; 'Authorization' = "Bearer $admin" }
    $uri = $base + $path
    $args = @{ Uri = $uri; Method = $method; Headers = $h; UseBasicParsing = $true; ContentType = 'application/json'; TimeoutSec = 60 }
    if ($body -ne $null) { $args['Body'] = $body }
    try {
        $r = Invoke-WebRequest @args
        $script:last = $r.Content
        "### $method $path $body`n-> $($r.StatusCode)`n$(Short $r.Content)`n"
    } catch {
        $resp = $_.Exception.Response
        if ($resp -eq $null) { "### $method $path`n-> TRANSPORT $($_.Exception.Message)`n"; return }
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
        "### $method $path $body`n-> $([int]$resp.StatusCode)`n$(Short $sr.ReadToEnd())`n"
    }
}

function Short($text) {
    if ($text -eq $null) { return '<null>' }
    if ($text.Length -gt 260) { $text.Substring(0, 260) + '...' } else { $text }
}

$b = '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":1,"currency":"IDR"'

Call POST '/api/v1/subscriptions' ($b + ',"subscriber_email":123}')
Call POST '/api/v1/subscriptions' ($b + ',"subscriber_email":"nope"}')
Call POST '/api/v1/subscriptions' ($b + ',"currency":"ID"}')
Call POST '/api/v1/subscriptions' ($b + ',"trial_ends_at":"nope"}')
Call POST '/api/v1/subscriptions' ($b + ',"plan_description":123}')
Call POST '/api/v1/subscriptions' ($b + ',"amount":[1]}')
Call POST '/api/v1/subscriptions' ($b + ',"payment_gateway_id":123}')

Call POST '/api/v1/subscriptions' ($b + '}')
$id = ($script:last | ConvertFrom-Json).data.id
"`nID=$id`n"

Call PATCH "/api/v1/subscriptions/$id" '{"subscriber_name":""}'
Call PATCH "/api/v1/subscriptions/$id" '{"billing_cycle":""}'
Call PATCH "/api/v1/subscriptions/$id" '{"status":""}'
Call PATCH "/api/v1/subscriptions/$id" '{"auto_renew":2}'
Call PATCH "/api/v1/subscriptions/$id" '{"amount":"abc"}'
Call PATCH "/api/v1/subscriptions/$id" '{"trial_ends_at":"nope"}'
Call PATCH "/api/v1/subscriptions/$id" '{"subscriber_phone":123}'
Call PATCH "/api/v1/subscriptions/$id" '{"payment_gateway_id":"019b76da-3b39-77b1-aaa2-40e51ab1f388"}'
Call PATCH "/api/v1/subscriptions/$id" '{"cancellation_reason":123}'
Call DELETE "/api/v1/subscriptions/$id" $null
