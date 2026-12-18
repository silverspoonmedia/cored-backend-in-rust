$token = (Get-Content 'C:\laragon\www\cored-backend\storage\token.txt' -Raw).Trim()
$headers = @{ 'Accept' = 'application/json'; 'X-SPA-Origin' = '1'; 'X-SPA-Locale' = $env:PROBE_LOCALE; 'Authorization' = "Bearer $token" }

function Hit($method, $path, $body) {
    $params = @{ Uri = "http://127.0.0.1:8000$path"; Method = $method; Headers = $headers; UseBasicParsing = $true; TimeoutSec = 15 }
    if ($body) { $params['Body'] = $body; $params['ContentType'] = 'application/json' }
    try {
        $r = Invoke-WebRequest @params
        $status = $r.StatusCode
        $json = $r.Content | ConvertFrom-Json
    } catch {
        $resp = $_.Exception.Response
        $status = [int]$resp.StatusCode
        $reader = New-Object System.IO.StreamReader($resp.GetResponseStream())
        $json = $reader.ReadToEnd() | ConvertFrom-Json
    }
    if ($json.errors) {
        "=== $method $path [$body] -> $status " + ($json | ConvertTo-Json -Depth 5 -Compress)
    } elseif ($json.data -and $json.data.settings) {
        "=== $method $path [$body] -> $status message=$($json.message) keys=$($json.data.settings.PSObject.Properties.Name.Count)"
    } else {
        "=== $method $path [$body] -> $status " + ($json | ConvertTo-Json -Depth 5 -Compress)
    }
}

Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":""}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":null}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_hcaptcha_enabled":null}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_hcaptcha_enabled":"maybe"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":1.5}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":1.0}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":"01"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":true}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":[1]}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":{"a":1}}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt.ttl":"600"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_notifications_delivery":"bogus"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_notifications_delivery":"realtime"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_mail_from_name":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_mail_from_name":123}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":"abc","platform_hcaptcha_enabled":"x"}'
Hit 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_typo":1,"platform_jwt_ttl":"600"}'
Hit 'PUT' '/api/v1/admin/settings/identity' '{"identity_discord_connections_snapshot_max_age_minutes":"120"}'
Hit 'PUT' '/api/v1/admin/settings/nope' '{"x":1}'
Hit 'GET' '/api/v1/admin/settings/identity' $null
Hit 'GET' '/api/v1/admin/settings/groups/' $null
Hit 'GET' '/api/v1/admin/settings/Platform' $null
