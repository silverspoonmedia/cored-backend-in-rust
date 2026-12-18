$lines = Get-Content 'C:\laragon\www\cored-backend\storage\tokens.txt'
$admin = ($lines | Where-Object { $_ -like 'admin@example.com => *' })-split '=>')[1].Trim()
$user  = ($lines | Where-Object { $_ -like 'user@example.com => *' })-split '=>')[1].Trim()
"admin token len=$($admin.Length) user token len=$($user.Length)"

function Hit($token, $method, $path, $body, $locale) {
    $headers = @{ 'Accept' = 'application/json'; 'X-SPA-Origin' = '1'; 'X-SPA-Locale' = $locale; 'Authorization' = "Bearer $token" }
    $params = @{ Uri = "http://127.0.0.1:8000$path"; Method = $method; Headers = $headers; UseBasicParsing = $true; TimeoutSec = 15 }
    if ($body) { $params['Body'] = $body; $params['ContentType'] = 'application/json' }
    try { $r = Invoke-WebRequest @params; $s = $r.StatusCode; $c = $r.Content }
    catch {
        $resp = $_.Exception.Response; $s = [int]$resp.StatusCode
        $c = (New-Object System.IO.StreamReader($resp.GetResponseStream())).ReadToEnd()
    }
    "$method $path [$locale] -> $s $c"
}

Hit $user 'GET' '/api/v1/admin/settings/groups' $null 'en'
Hit $user 'GET' '/api/v1/admin/settings/platform' $null 'en'
Hit $admin 'GET' '/api/v1/admin/settings/nope' $null 'id'
Hit $admin 'GET' '/api/v1/admin/settings/nope' $null 'en'
Hit $admin 'PUT' '/api/v1/admin/settings/platform' '{}' 'id'
Hit $admin 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_ttl":"abc"}' 'id'
Hit $admin 'PUT' '/api/v1/admin/settings/platform' '{"platform_jwt_typo":1,"platform_jwt_ttl":"600"}' 'id'
Hit $admin 'GET' '/api/v1/admin/settings/nope' $null 'en'
Hit $admin 'GET' '/api/v1/admin/settings/groups' $null 'id'

