param([string]$Base = 'http://127.0.0.1:8000')

$accounts = @{
    admin   = 'admin@example.com'
    finance = 'finance@example.com'
    user    = 'user@example.com'
}

foreach ($key in $accounts.Keys) {
    $body = "{`"email`":`"$($accounts[$key])`",`"password`":`"123456789`"}"
    try {
        $r = Invoke-WebRequest -Uri "$Base/api/v1/auth/login" -Method POST -Headers @{ 'X-SPA-Origin' = '1'; 'Accept' = 'application/json'; 'Content-Type' = 'application/json' } -Body $body -UseBasicParsing -TimeoutSec 30
        $token = ($r.Content | ConvertFrom-Json).data.access_token
        if ($token) {
            Set-Content -Path "tools/parity/fixtures/$key.jwt" -Value $token -NoNewline
            "minted $key ($($token.Length) chars)"
        } else {
            "login for $key returned no access_token: $($r.Content.Substring(0,200))"
        }
    } catch {
        $resp = $_.Exception.Response
        if ($resp) {
            $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
            "login $key failed $([int]$resp.StatusCode): $($sr.ReadToEnd())"
        } else {
            "login $key failed: $($_.Exception.Message)"
        }
    }
}
