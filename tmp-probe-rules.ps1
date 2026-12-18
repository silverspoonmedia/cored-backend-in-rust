$token = (Get-Content "C:\laragon\www\cored-backend\tmp-tok-admin.txt" -Raw).Trim()
$base = "http://127.0.0.1:8000/api/v1"

function Probe([string]$label, [string]$json) {
    $file = Join-Path $PSScriptRoot "tmp-body.json"
    Set-Content -Path $file -Value $json -Encoding ascii -NoNewline
    $out = & curl.exe -s -o "$PSScriptRoot\tmp-resp.txt" -w "%{http_code}" -X PUT "$base/admin/settings/platform" `
        -H "Accept: application/json" -H "X-SPA-Origin: 1" -H "X-SPA-Locale: en" `
        -H "Authorization: Bearer $token" -H "Content-Type: application/json" --data-binary "@$file"
    $raw = Get-Content "$PSScriptRoot\tmp-resp.txt" -Raw
    $parsed = $raw | ConvertFrom-Json
    $msg = if ($parsed.status -eq "success") { "OK" } else { $parsed.message }
    "$label => $out $msg"
}

$cases = @(
    @{ n = 'int true'; j = '{"platform_jwt_ttl":true}' },
    @{ n = 'int false'; j = '{"platform_jwt_ttl":false}' },
    @{ n = 'int null'; j = '{"platform_jwt_ttl":null}' },
    @{ n = 'int empty'; j = '{"platform_jwt_ttl":""}' },
    @{ n = 'int space1'; j = '{"platform_jwt_ttl":" 1"}' },
    @{ n = 'int 1space'; j = '{"platform_jwt_ttl":"1 "}' },
    @{ n = 'int 1.0'; j = '{"platform_jwt_ttl":"1.0"}' },
    @{ n = 'int 1e3'; j = '{"platform_jwt_ttl":"1e3"}' },
    @{ n = 'int 0x10'; j = '{"platform_jwt_ttl":"0x10"}' },
    @{ n = 'int big'; j = '{"platform_jwt_ttl":"9999999999999999999999"}' },
    @{ n = 'bool string1'; j = '{"platform_hcaptcha_enabled":"1"}' },
    @{ n = 'bool stringtrue'; j = '{"platform_hcaptcha_enabled":"true"}' },
    @{ n = 'bool zero'; j = '{"platform_hcaptcha_enabled":0}' },
    @{ n = 'bool empty'; j = '{"platform_hcaptcha_enabled":""}' },
    @{ n = 'bool null'; j = '{"platform_hcaptcha_enabled":null}' },
    @{ n = 'bool 2'; j = '{"platform_hcaptcha_enabled":2}' },
    @{ n = 'numeric true'; j = '{"platform_inference_default_input_per_million_usd":true}' },
    @{ n = 'numeric null'; j = '{"platform_inference_default_input_per_million_usd":null}' },
    @{ n = 'numeric empty'; j = '{"platform_inference_default_input_per_million_usd":""}' },
    @{ n = 'numeric string5'; j = '{"platform_inference_default_input_per_million_usd":"5"}' },
    @{ n = 'numeric space5'; j = '{"platform_inference_default_input_per_million_usd":" 5 "}' },
    @{ n = 'numeric 1e3'; j = '{"platform_inference_default_input_per_million_usd":"1e3"}' },
    @{ n = 'string num'; j = '{"platform_mail_from_name":5}' },
    @{ n = 'string true'; j = '{"platform_mail_from_name":true}' },
    @{ n = 'string null'; j = '{"platform_mail_from_name":null}' },
    @{ n = 'string empty'; j = '{"platform_mail_from_name":""}' },
    @{ n = 'string 255'; j = ('{"platform_mail_from_name":"' + ('a' * 255) + '" }') },
    @{ n = 'string 256'; j = ('{"platform_mail_from_name":"' + ('a' * 256) + '" }') },
    @{ n = 'enum num5'; j = '{"platform_notifications_delivery":5}' },
    @{ n = 'enum empty'; j = '{"platform_notifications_delivery":""}' },
    @{ n = 'enum null'; j = '{"platform_notifications_delivery":null}' }
)

foreach ($c in $cases) { Probe $c.n $c.j; if ($c.n -notmatch 'bad|true|false|null|empty|big|space1|1space|1\.0|1e3|0x10|num5|num|2$|zero|stringtrue|string1|255|256') { } }

# Restore the stored rows the probes touched.
Probe 'restore' '{"platform_jwt_ttl":250,"platform_hcaptcha_enabled":true,"platform_inference_default_input_per_million_usd":2.5,"platform_mail_from_name":"Laravel","platform_notifications_delivery":"realtime"}'
