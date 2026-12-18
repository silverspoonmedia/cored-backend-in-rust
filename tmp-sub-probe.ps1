param([string]$Base = 'http://127.0.0.1:8000')
$admin = (Get-Content tools/parity/fixtures/admin.jwt -Raw).Trim()
$user = (Get-Content tools/parity/fixtures/user.jwt -Raw).Trim()

function Call($method, $path, $token, $body) {
    $h = @{ 'X-SPA-Origin' = '1'; 'Accept' = 'application/json' }
    if ($token -eq 'admin') { $h['Authorization'] = "Bearer $admin" }
    elseif ($token -eq 'user') { $h['Authorization'] = "Bearer $user" }
    $args = @{ Uri = "$Base$path"; Method = $method; Headers = $h; UseBasicParsing = $true; ContentType = 'application/json' }
    if ($body -ne $null) { $args['Body'] = $body }
    try {
        $r = Invoke-WebRequest @args
        "$method $path [$token] -> $($r.StatusCode) $($r.Content)"
    } catch {
        $resp = $_.Exception.Response
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
        "$method $path [$token] -> $([int]$resp.StatusCode) $($sr.ReadToEnd())"
    }
}

Call GET '/api/v1/subscriptions' $null $null
Call GET '/api/v1/subscriptions' 'user' $null
Call GET '/api/v1/subscriptions?display_mode=query' 'admin' $null
Call GET '/api/v1/subscriptions?display_mode=full' 'admin' $null
Call GET '/api/v1/subscriptions?per_page=0' 'admin' $null
Call GET '/api/v1/subscriptions?page=0' 'admin' $null
Call GET '/api/v1/subscriptions/abc' $null $null
Call GET '/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388' $null $null
Call GET '/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388' 'admin' $null
Call POST '/api/v1/subscriptions' $null $null
Call POST '/api/v1/subscriptions' 'user' '{}'
Call POST '/api/v1/subscriptions' 'admin' '{}'
Call POST '/api/v1/subscriptions' 'admin' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1000"}'
Call POST '/api/v1/subscriptions' 'admin' '{"subscriber_name":"A","subscriber_email":"bad","plan_name":"P","billing_cycle":"hourly","amount":-1,"currency":"ID"}'
Call POST '/api/v1/subscriptions' 'admin' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1000","payment_gateway_id":"abc"}'
Call POST '/api/v1/subscriptions' 'admin' '{"subscriber_name":"A","subscriber_email":"a@example.com","plan_name":"P","billing_cycle":"monthly","amount":"1000","payment_gateway_id":"019b76da-3b39-77b1-aaa2-40e51ab1f388"}'
Call PUT '/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388' $null $null
Call PATCH '/api/v1/subscriptions/abc' $null '{}'
Call DELETE '/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388' 'admin' $null
