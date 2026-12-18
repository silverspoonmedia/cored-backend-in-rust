$token = (Get-Content 'C:\laragon\www\cored-backend\storage\token.txt' -Raw).Trim()
$headers = @{ 'Accept' = 'application/json'; 'X-SPA-Origin' = '1'; 'X-SPA-Locale' = 'id'; 'Authorization' = "Bearer $token" }

function Hit($method, $path, $body) {
    try {
        $params = @{ Uri = "http://127.0.0.1:8000$path"; Method = $method; Headers = $headers; UseBasicParsing = $true; TimeoutSec = 10 }
        if ($body) { $params['Body'] = $body; $params['ContentType'] = 'application/json' }
        $r = Invoke-WebRequest @params
        "=== $method $path -> $($r.StatusCode)"
        $r.Content
    } catch {
        $resp = $_.Exception.Response
        if ($resp) {
            $reader = New-Object System.IO.StreamReader($resp.GetResponseStream())
            "=== $method $path -> $([int]$resp.StatusCode)"
            $reader.ReadToEnd()
        } else { "=== $method $path -> ERR $($_.Exception.Message)" }
    }
}

Hit 'GET' '/api/v1/admin/settings/groups' $null
Hit 'GET' '/api/v1/admin/settings/platform' $null
Hit 'GET' '/api/v1/admin/settings/nope' $null
Hit 'PUT' '/api/v1/admin/settings/platform' '{}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":"600"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":"abc"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_hcaptcha_enabled":"maybe"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_typo":1}'

