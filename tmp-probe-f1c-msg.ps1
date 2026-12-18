$token = (Get-Content "C:\laragon\www\cored-backend\tmp-tok-admin.txt" -Raw).Trim()
$base = "http://127.0.0.1:8000/api/v1"
$file = Join-Path $PSScriptRoot "tmp-msg-body.json"
$resp = Join-Path $PSScriptRoot "tmp-msg-resp.txt"
function Put([string]$label, [string]$json, [string]$locale) {
    Set-Content -Path $file -Value $json -Encoding ascii -NoNewline
    $code = & curl.exe -s -o $resp -w "%{http_code}" -X PUT "$base/admin/settings/platform" -H "Accept: application/json" -H "X-SPA-Origin: 1" -H "X-SPA-Locale: $locale" -H "Authorization: Bearer $token" -H "Content-Type: application/json" --data-binary "@$file"
    $raw = (Get-Content $resp -Raw).Trim()
    "$label [$locale] $code $raw"
}
$long = '{"platform_mail_from_name":"' + ('x' * 300) + '"}'
foreach ($loc in @("en","id")) {
  Put "max-string" $long $loc
  Put "int-abc" '{"platform_jwt_ttl":"abc"}' $loc
  Put "numeric-abc" '{"platform_inference_default_input_per_million_usd":"abc"}' $loc
  Put "bool-maybe" '{"platform_hcaptcha_enabled":"maybe"}' $loc
  Put "string-array" '{"platform_mail_from_name":["x"]}' $loc
  Put "in-nope" '{"platform_notifications_delivery":"nope"}' $loc
  Put "unknown-key" '{"platform_jwt_typo":1}' $loc
  Put "empty" '{}' $loc
  Put "two-errors" '{"platform_jwt_ttl":"abc","platform_notifications_delivery":"nope"}' $loc
}
