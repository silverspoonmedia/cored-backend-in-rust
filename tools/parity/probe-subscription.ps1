using namespace System.Net
using namespace System.IO

$ErrorActionPreference = 'Stop'

function Get-Fixture($name) {
    (Get-Content "C:\Users\Administrator\Documents\project\rust\cored-backend-in-rust\tools\parity\fixtures\$name.jwt" -Raw).Trim()
}

$adminTok = Get-Fixture 'admin'
$userTok = Get-Fixture 'user'
$financeTok = Get-Fixture 'finance'

$missing = '019b76da-3b39-77b1-aaa2-40e51ab1f388'

$steps = @(
    @{m='GET';    p='/api/v1/subscriptions';                     a=''; }
    @{m='GET';    p='/api/v1/subscriptions';                     a='Bearer expired-token'; }
    @{m='GET';    p='/api/v1/subscriptions';                     a='Bearer fixture:user'; }
    @{m='GET';    p='/api/v1/subscriptions';                     a='Bearer fixture:admin'; }
    @{m='GET';    p='/api/v1/subscriptions?page=1&per_page=2';   a='Bearer fixture:admin'; }
    @{m='GET';    p='/api/v1/subscriptions?display_mode=full';   a='Bearer fixture:admin'; }
    @{m='GET';    p='/api/v1/subscriptions?per_page=0';          a='Bearer fixture:admin'; }
    @{m='GET';    p="/api/v1/subscriptions/$missing";            a=''; }
    @{m='GET';    p="/api/v1/subscriptions/$missing";            a='Bearer expired-token'; }
    @{m='GET';    p="/api/v1/subscriptions/$missing";            a='Bearer fixture:admin'; }
    @{m='GET';    p='/api/v1/subscriptions/abc';                 a='Bearer fixture:admin'; }

    @{m='POST';   p='/api/v1/subscriptions'; a=''; b='{}' }
    @{m='POST';   p='/api/v1/subscriptions'; a='Bearer expired-token'; b='{}' }
    @{m='POST';   p='/api/v1/subscriptions'; a='Bearer fixture:user'; b='{}' }
    @{m='POST';   p='/api/v1/subscriptions'; a='Bearer fixture:admin'; b='{}' }
    @{m='POST';   p='/api/v1/subscriptions'; a='Bearer fixture:finance'; b='{}' }
    @{m='POST';   p='/api/v1/subscriptions'; a='Bearer fixture:admin'; b='{"subscriber_name":"","subscriber_email":"not-an-email","plan_name":"","billing_cycle":"hourly","amount":-3,"currency":"IDRX","status":"sleeping","trial_ends_at":"nope","started_at":"nope","expires_at":"nope","auto_renew":"maybe","payment_gateway_id":"abc","metadata":"x"}' }
    @{m='POST';   p='/api/v1/subscriptions'; a='Bearer fixture:admin'; b='{"subscriber_name":"Parity Probe","subscriber_email":"probe@example.com","subscriber_phone":"0812","plan_name":"Probe Plan","plan_description":"desc","billing_cycle":"monthly","amount":149000,"status":"trial","auto_renew":true,"payment_gateway_id":null,"metadata":{"a":1}}' }
    @{m='POST';   p='/api/v1/subscriptions'; a='Bearer fixture:admin'; b='{"subscriber_name":"Parity Probe Two","subscriber_email":"probe2@example.com","plan_name":"Probe Plan 2","billing_cycle":"yearly","amount":"250000.5"}' }
    @{m='POST';   p='/api/v1/subscriptions'; a='Bearer fixture:admin'; b='{"subscriber_name":"Parity Probe Three","subscriber_email":"probe3@example.com","plan_name":"Probe Plan 3","billing_cycle":"daily","amount":0,"currency":"usd"}' }

    @{m='PUT';    p="/api/v1/subscriptions/$missing"; a='Bearer expired-token'; b='{"plan_name":"x"}' }
    @{m='PUT';    p="/api/v1/subscriptions/$missing"; a='Bearer fixture:admin'; b='{"plan_name":"x"}' }
    @{m='PUT';    p='/api/v1/subscriptions/abc'; a='Bearer fixture:admin'; b='{"plan_name":"x"}' }
    @{m='PATCH';  p="/api/v1/subscriptions/$missing"; a=''; b='{}' }
    @{m='DELETE'; p="/api/v1/subscriptions/$missing"; a='Bearer fixture:admin'; }
    @{m='DELETE'; p='/api/v1/subscriptions/abc'; a='Bearer fixture:admin'; }
)

$i = 0
foreach ($s in $steps) {
    foreach ($base in @('http://127.0.0.1:8000', 'http://127.0.0.1:8001')) {
        $wc = New-Object WebClient
        $wc.Headers.Add('X-SPA-Origin', '1')
        $wc.Headers.Add('Accept', 'application/json')
        $auth = switch ($s.a) {
            'Bearer fixture:admin'   { "Bearer $adminTok" }
            'Bearer fixture:user'    { "Bearer $userTok" }
            'Bearer fixture:finance' { "Bearer $financeTok" }
            'Bearer expired-token'   { 'Bearer expired-token' }
            default                  { $null }
        }
        if ($auth) { $wc.Headers.Add('Authorization', $auth) }
        if ($s.b) { $wc.Headers.Add('Content-Type', 'application/json') }
        try {
            $body = if ($s.b) { $wc.UploadString($base + $s.p, $s.m, $s.b) } else { $wc.DownloadString($base + $s.p) }
            $code = 200
        } catch [System.Net.WebException] {
            $resp = $_.Exception.Response
            $code = [int]$resp.StatusCode
            $rd = New-Object StreamReader($resp.GetResponseStream())
            $body = $rd.ReadToEnd()
        }
        Write-Output ("step{0,2} {1} {2,-6} {3} -> {4} {5}" -f $i, $base.Split(':')[-1], $s.m, $s.p, $code, ($body -replace '\s+', ' '))
    }
    $i++
}
