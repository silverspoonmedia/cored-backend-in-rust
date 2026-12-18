param([string]$Base = 'http://127.0.0.1:8000')
$admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$script:last = $null

function Call($method, $path, $body) {
    $h = @{ 'X-SPA-Origin' = '1'; 'Accept' = 'application/json'; 'Authorization' = "Bearer $admin" }
    $args = @{ Uri = "$Base$path"; Method = $method; Headers = $h; UseBasicParsing = $true; ContentType = 'application/json'; TimeoutSec = 60 }
    if ($body -ne $null) { $args['Body'] = $body }
    try {
        $r = Invoke-WebRequest @args
        $script:last = $r.Content
        "### $method $path`n-> $($r.StatusCode)`n$(Short $r.Content)`n"
    } catch {
        $resp = $_.Exception.Response
        if ($resp -eq $null) { "### $method $path`n-> TRANSPORT $($_.Exception.Message)`n"; return }
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
        "### $method $path`n-> $([int]$resp.StatusCode)`n$(Short $sr.ReadToEnd())`n"
    }
}

function Short($text) {
    if ($text -eq $null) { return '<null>' }
    if ($text.Length -gt 300) { $text.Substring(0, 300) + '...' } else { $text }
}

Call GET '/api/v1/subscriptions?display_mode=' $null
Call GET '/api/v1/subscriptions?search=' $null
Call GET '/api/v1/subscriptions?page=abc' $null
Call GET '/api/v1/subscriptions?per_page=101' $null

Call POST '/api/v1/subscriptions' '{"subscriber_name":"Edge Base","subscriber_email":"edge@example.com","plan_name":"P","billing_cycle":"monthly","amount":"5","currency":"IDR"}'
$id = ($script:last | ConvertFrom-Json).data.id
"`nID=$id"
Call PATCH "/api/v1/subscriptions/$id" '{"subscriber_email":""}'
Call PATCH "/api/v1/subscriptions/$id" '{"subscriber_email":123}'
Call PATCH "/api/v1/subscriptions/$id" '{"metadata":"x"}'
Call PATCH "/api/v1/subscriptions/$id" '{"currency":""}'
Call PATCH "/api/v1/subscriptions/$id" '{"amount":"-1"}'
Call PATCH "/api/v1/subscriptions/$id" '{"cancelled_at":"nope"}'
Call PATCH "/api/v1/subscriptions/$id" '{"status":"active","subscriber_phone":null,"plan_description":null}'
Call DELETE "/api/v1/subscriptions/$id" $null
