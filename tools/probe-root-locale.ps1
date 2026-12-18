$root = [System.IO.File]::ReadAllText('C:\laragon\www\cored-backend\storage\token-root.txt')

function Hit($token, $method, $path, $body, $locale) {
    $headers = @{ 'Accept' = 'application/json'; 'X-SPA-Origin' = '1'; 'Authorization' = "Bearer $token" }
    if ($locale) { $headers['X-SPA-Locale'] = $locale }
    $params = @{ Uri = "http://127.0.0.1:8000$path"; Method = $method; Headers = $headers; UseBasicParsing = $true; TimeoutSec = 15 }
    if ($body) { $params['Body'] = $body; $params['ContentType'] = 'application/json' }
    try { $r = Invoke-WebRequest @params; $s = $r.StatusCode; $c = $r.Content }
    catch {
        $resp = $_.Exception.Response; $s = [int]$resp.StatusCode
        $c = (New-Object System.IO.StreamReader($resp.GetResponseStream())).ReadToEnd()
    }
    "$method $path [$locale] -> $s $c"
}

Hit $root 'GET' '/api/v1/admin/settings/groups' $null $null
Hit $root 'GET' '/api/v1/admin/settings/groups' $null 'en'
Hit $root 'GET' '/api/v1/admin/settings/nope' $null $null
Hit $root 'PUT' '/api/v1/admin/settings/platform' '{}' $null
Hit $root 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":"abc"}' $null
Hit $root 'PUT' '/api/v1/admin/settings/nope' '{}' $null
