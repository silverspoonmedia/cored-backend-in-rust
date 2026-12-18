param([string]$Base = 'http://127.0.0.1:8000')
$admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$script:last = $null

function Call($method, $path, $body) {
    $h = @{ 'X-SPA-Origin' = '1'; 'Accept' = 'application/json'; 'Authorization' = "Bearer $admin" }
    $args = @{ Uri = "$Base$path"; Method = $method; Headers = $h; UseBasicParsing = $true; ContentType = 'application/json' }
    if ($body -ne $null) { $args['Body'] = $body }
    try {
        $r = Invoke-WebRequest @args
        $script:last = $r.Content
        "### $method $path -> $($r.StatusCode)"
        Short $r.Content
    } catch {
        $resp = $_.Exception.Response
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
        $text = $sr.ReadToEnd()
        $script:last = $text
        "### $method $path -> $([int]$resp.StatusCode)"
        Short $text
    }
    ''
}

function Short($text) {
    if ($text.Length -gt 1600) { $text.Substring(0, 1600) + '...' } else { $text }
}

Call POST '/api/v1/subscriptions' '{"subscriber_name":"Create Probe","subscriber_email":"cp@example.com","plan_name":"Gold","billing_cycle":"monthly","amount":"250000","currency":"IDR"}'
$id = ($script:last | ConvertFrom-Json).data.id
"`nCREATED=$id"
Call POST '/api/v1/subscriptions' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1","payment_gateway_id":""}'
Call POST '/api/v1/subscriptions' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1","subscriber_phone":"123456789012345678901234567890123"}'
Call POST '/api/v1/subscriptions' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1","auto_renew":"yes"}'
Call POST '/api/v1/subscriptions' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1","metadata":"x"}'
Call POST '/api/v1/subscriptions' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1","started_at":"not-a-date"}'
Call POST '/api/v1/subscriptions' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"abc"}'
Call POST '/api/v1/subscriptions' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1","currency":"rupee"}'
Call POST '/api/v1/subscriptions' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1","status":"zombie"}'
Call PUT "/api/v1/subscriptions/$id" '{"subscriber_email":"nope"}'
Call PUT "/api/v1/subscriptions/$id" '{}'
Call PUT "/api/v1/subscriptions/$id" '{"cancelled_at":"2026-03-01","cancellation_reason":"bye","plan_description":"d"}'
Call DELETE "/api/v1/subscriptions/$id" $null
