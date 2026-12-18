using namespace System.Net
using namespace System.IO

$ErrorActionPreference = 'Stop'

function Get-Fixture($name) {
    (Get-Content "C:\Users\Administrator\Documents\project\rust\cored-backend-in-rust\tools\parity\fixtures\$name.jwt" -Raw).Trim()
}

$userTok = Get-Fixture 'user'
$fixtures = @{
    'Bearer fixture:user'  = "Bearer $userTok"
    'Bearer expired-token' = 'Bearer expired-token'
    ''                     = $null
}

# step index (0-based in YAML order) -> method, path, fixture auth key, body
$steps = @(
    @{m='GET';     p='/api/v1/services';                                                          a='' },
    @{m='GET';     p='/api/v1/services';                                                          a='Bearer expired-token' },
    @{m='GET';     p='/api/v1/services?page=1';                                                   a='' },
    @{m='GET';     p='/api/v1/services';                                                          a='' },
    @{m='GET';     p='/api/v1/services';                                                          a='Bearer fixture:user' },
    @{m='GET';     p='/api/v1/services?page=1';                                                   a='Bearer fixture:user' },
    @{m='GET';     p='/api/v1/services/options';                                                  a='' },
    @{m='GET';     p='/api/v1/services/options';                                                  a='Bearer fixture:user' },
    @{m='GET';     p='/api/v1/services/019b76da-3b39-77b1-aaa2-40e51ab1f388';                     a='' },
    @{m='GET';     p='/api/v1/services/019b76da-3b39-77b1-aaa2-40e51ab1f388';                     a='Bearer expired-token' },
    @{m='GET';     p='/api/v1/services/019b76da-3b39-77b1-aaa2-40e51ab1f388';                     a='Bearer fixture:user' },
    @{m='POST';    p='/api/v1/services';                                                          a='';   b='{"code":"parity_probe","name":"Parity Probe","billing_interval":"monthly","status":"active"}' },
    @{m='POST';    p='/api/v1/services';                                                          a='Bearer expired-token'; b='{"code":"parity_probe","name":"Parity Probe","billing_interval":"monthly","status":"active"}' },
    @{m='POST';    p='/api/v1/services';                                                          a='Bearer fixture:user'; b='{"code":"parity_probe","name":"Parity Probe","billing_interval":"monthly","status":"active"}' },
    @{m='PUT';     p='/api/v1/services/019b76da-3b39-77b1-aaa2-40e51ab1f388';                     a='Bearer expired-token'; b='{"name":"Renamed"}' },
    @{m='PUT';     p='/api/v1/services/019b76da-3b39-77b1-aaa2-40e51ab1f388';                     a='Bearer fixture:user'; b='{"name":"Renamed"}' },
    @{m='DELETE';  p='/api/v1/services/019b76da-3b39-77b1-aaa2-40e51ab1f388';                     a='Bearer expired-token' },
    @{m='DELETE';  p='/api/v1/services/019b76da-3b39-77b1-aaa2-40e51ab1f388';                     a='Bearer fixture:user' },
    @{m='POST';    p='/api/v1/services/019b76da-3b39-77b1-aaa2-40e51ab1f388/checkout';            a='Bearer expired-token'; b='{"currency":"IDR","quantity":1}' },
    @{m='POST';    p='/api/v1/services/019b76da-3b39-77b1-aaa2-40e51ab1f388/checkout';            a='Bearer fixture:user'; b='{"currency":"IDR","quantity":1}' },
    @{m='GET';     p='/api/v1/service-purchases/019b76da-3b39-77b1-aaa2-40e51ab1f388';            a='' },
    @{m='GET';     p='/api/v1/service-purchases/019b76da-3b39-77b1-aaa2-40e51ab1f388';            a='Bearer expired-token' },
    @{m='GET';     p='/api/v1/service-purchases/019b76da-3b39-77b1-aaa2-40e51ab1f388';            a='Bearer fixture:user' },
    @{m='GET';     p='/api/v1/service-purchases/abc';                                             a='Bearer fixture:user' },
    @{m='PATCH';   p='/api/v1/service-purchases/019b76da-3b39-77b1-aaa2-40e51ab1f388/quantity';   a='Bearer expired-token'; b='{"quantity":2}' },
    @{m='PATCH';   p='/api/v1/service-purchases/abc/quantity';                                    a=''; b='{"quantity":2}' },
    @{m='PATCH';   p='/api/v1/service-purchases/019b76da-3b39-77b1-aaa2-40e51ab1f388/quantity';   a=''; b='{"quantity":2}' },
    @{m='PATCH';   p='/api/v1/service-purchases/019b76da-3b39-77b1-aaa2-40e51ab1f388/quantity';   a='Bearer fixture:user'; b='{"quantity":2}' }
)

$i = 0
foreach ($s in $steps) {
    foreach ($base in @('http://127.0.0.1:8000', 'http://127.0.0.1:8001')) {
        $wc = New-Object WebClient
        $wc.Headers.Add('X-SPA-Origin', '1')
        $wc.Headers.Add('Accept', 'application/json')
        $auth = $fixtures[[string]$s.a]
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
