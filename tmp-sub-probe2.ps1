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
        "`n### $method $path -> $($r.StatusCode)"
        Format-Line $r.Content
    } catch {
        $resp = $_.Exception.Response
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
        $text = $sr.ReadToEnd()
        $script:last = $text
        "`n### $method $path -> $([int]$resp.StatusCode)"
        Format-Line $text
    }
}

function Format-Line($text) {
    if ($text.Length -gt 3000) { $text.Substring(0, 3000) + '...' } else { $text }
}

$null = Call POST '/api/v1/subscriptions' '{"subscriber_name":"Probe One","subscriber_email":"probe@example.com","subscriber_phone":"+62811","plan_name":"Gold","plan_description":"Gold plan","billing_cycle":"monthly","amount":"149000","currency":"IDR","status":"active","started_at":"2026-01-01","expires_at":"2026-02-01","auto_renew":true,"metadata":{"k":"v"}}'
if ($script:last) {
    $id = ($script:last | ConvertFrom-Json).data.id
    "`nID=$id"
    Call GET "/api/v1/subscriptions/$id" $null
    Call PUT "/api/v1/subscriptions/$id" '{"plan_name":"Silver","auto_renew":false}'
    Call PATCH "/api/v1/subscriptions/$id" '{"status":"expired"}'
    Call PUT "/api/v1/subscriptions/$id" '{"billing_cycle":"hourly"}'
    Call GET "/api/v1/subscriptions?search=Probe" $null
    Call GET "/api/v1/subscriptions?per_page=1&page=1" $null
    Call DELETE "/api/v1/subscriptions/$id" $null
    Call GET "/api/v1/subscriptions/$id" $null
}
