$ErrorActionPreference = 'Continue'
foreach ($port in 8000, 8001) {
    $base = "http://127.0.0.1:$port"
    $admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
    $h = @{ 'X-SPA-Origin' = '1'; 'Accept' = 'application/json'; 'Authorization' = "Bearer $admin" }
    "===== PORT $port"
    $body = '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":1}'
    try {
        $r = Invoke-WebRequest -Uri "$base/api/v1/subscriptions" -Method POST -Headers $h -Body $body -ContentType 'application/json' -UseBasicParsing -TimeoutSec 60
        "-> $($r.StatusCode)"
        $r.Content.Substring(0, [Math]::Min(400, $r.Content.Length))
    } catch {
        $resp = $_.Exception.Response
        if ($resp -eq $null) { "-> TRANSPORT $($_.Exception.Message)"; continue }
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
        $text = $sr.ReadToEnd()
        "-> $([int]$resp.StatusCode)"
        $text.Substring(0, [Math]::Min(400, $text.Length))
    }
    ""
}
