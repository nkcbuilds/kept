# Uploads an extension zip to the Chrome Web Store and submits it for review (API v2), signed in
# as a service account. Used by .github/workflows/release.yml and extension.yml.
#
#   CWS_SERVICE_ACCOUNT  the service account's JSON key (the whole file)
#   CWS_PUBLISHER_ID     Developer Dashboard > Account > Publisher ID
#   CWS_EXTENSION_ID     the 32-letter item ID from the dashboard
#
# The item must already exist: the first version is uploaded by hand in the dashboard, and the
# service account's email added under Account. See store/README.md.
param([Parameter(Mandatory)][string]$Zip)
$ErrorActionPreference = 'Stop'

foreach ($v in 'CWS_SERVICE_ACCOUNT', 'CWS_PUBLISHER_ID', 'CWS_EXTENSION_ID') {
    if (-not [Environment]::GetEnvironmentVariable($v)) { throw "$v is not set" }
}
$key = $env:CWS_SERVICE_ACCOUNT | ConvertFrom-Json
$item = "publishers/$env:CWS_PUBLISHER_ID/items/$env:CWS_EXTENSION_ID"
$api = 'https://chromewebstore.googleapis.com'

# A service account signs a JWT and trades it for an access token.
function B64Url([byte[]]$b) { [Convert]::ToBase64String($b).TrimEnd('=').Replace('+', '-').Replace('/', '_') }
$now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
$head = B64Url ([Text.Encoding]::UTF8.GetBytes('{"alg":"RS256","typ":"JWT"}'))
$claims = @{
    iss   = $key.client_email
    scope = 'https://www.googleapis.com/auth/chromewebstore'
    aud   = 'https://oauth2.googleapis.com/token'
    iat   = $now
    exp   = $now + 3600
} | ConvertTo-Json -Compress
$body = B64Url ([Text.Encoding]::UTF8.GetBytes($claims))
$rsa = [Security.Cryptography.RSA]::Create()
$rsa.ImportFromPem($key.private_key)
$sig = $rsa.SignData([Text.Encoding]::ASCII.GetBytes("$head.$body"), [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
$token = (Invoke-RestMethod -Method Post -Uri 'https://oauth2.googleapis.com/token' -Body @{
        grant_type = 'urn:ietf:params:oauth:grant-type:jwt-bearer'
        assertion  = "$head.$body.$(B64Url $sig)"
    }).access_token
$auth = @{ Authorization = "Bearer $token" }

Write-Host "Uploading $Zip"
$up = Invoke-RestMethod -Method Post -Uri "$api/upload/v2/${item}:upload" -Headers $auth -InFile $Zip -ContentType 'application/zip'
$state = $up.uploadState
for ($i = 0; $state -match 'IN_PROGRESS' -and $i -lt 60; $i++) {
    Start-Sleep -Seconds 5
    $state = (Invoke-RestMethod -Uri "$api/v2/${item}:fetchStatus" -Headers $auth).lastAsyncUploadState
}
if ($state -ne 'SUCCEEDED') { throw "Upload ended as $state" }
Write-Host "Uploaded version $($up.crxVersion)"

$pub = Invoke-RestMethod -Method Post -Uri "$api/v2/${item}:publish" -Headers $auth -ContentType 'application/json' -Body '{"publishType":"DEFAULT_PUBLISH"}'
Write-Host "Submitted for review: $($pub.state). It goes live by itself once approved."
foreach ($w in $pub.warningInfo.warnings) { Write-Host "::warning::$($w.reason): $($w.description)" }
