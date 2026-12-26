param(
    [string]$MsysRoot,
    [string]$OutputDirectory,
    [string]$NativeNoticeRoot
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$Target = "x86_64-pc-windows-gnu"

function Invoke-Checked([string]$Command, [string[]]$Arguments) {
    $Result = @(& $Command @Arguments)
    if ($LASTEXITCODE -ne 0) {
        throw "Command failed with exit code ${LASTEXITCODE}: $Command $Arguments"
    }
    return $Result
}

function Write-Text([string]$Path, [string[]]$Lines) {
    [IO.File]::WriteAllLines($Path, $Lines, [Text.UTF8Encoding]::new($false))
}

function Write-Manifest([string]$Root, [string]$Path) {
    $Lines = @(Get-ChildItem -LiteralPath $Root -File -Recurse | Sort-Object FullName | ForEach-Object {
        $Relative = $_.FullName.Substring($Root.Length + 1).Replace('\', '/')
        "{0}  {1}" -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $Relative
    })
    Write-Text $Path $Lines
}

function Write-NoticeBundle([string]$Source, [string]$Destination) {
    $Groups = [ordered]@{}
    foreach ($File in Get-ChildItem -LiteralPath $Source -File -Recurse | Sort-Object FullName) {
        $Relative = $File.FullName.Substring($Source.Length + 1)
        if ($File.Name.EndsWith(".tar.xz")) {
            # Keep the original dependency sources available alongside the notices.
            $Archive = Join-Path (Split-Path $Destination -Parent) $Relative
            New-Item -ItemType Directory -Path (Split-Path $Archive -Parent) -Force | Out-Null
            Copy-Item -LiteralPath $File.FullName -Destination $Archive
            continue
        }
        $Digest = (Get-FileHash -LiteralPath $File.FullName -Algorithm SHA256).Hash
        if (-not $Groups.Contains($Digest)) { $Groups[$Digest] = [Collections.Generic.List[IO.FileInfo]]::new() }
        $Groups[$Digest].Add($File)
    }
    New-Item -ItemType Directory -Path (Split-Path $Destination -Parent) -Force | Out-Null
    $Encoding = [Text.UTF8Encoding]::new($false)
    $Stream = [IO.File]::Create($Destination)
    try {
        $Header = $Encoding.GetBytes("Third-party notices for Stickies (Windows)`nEach section lists all original paths sharing the following text.`n")
        $Stream.Write($Header, 0, $Header.Length)
        foreach ($Group in $Groups.Values) {
            $Paths = @($Group | ForEach-Object { $_.FullName.Substring($Source.Length + 1).Replace('\', '/') })
            $Header = $Encoding.GetBytes("`n" + ('=' * 72) + "`n" + ($Paths -join "`n") + "`n`n")
            $Stream.Write($Header, 0, $Header.Length)
            $Bytes = [IO.File]::ReadAllBytes($Group[0].FullName)
            $Stream.Write($Bytes, 0, $Bytes.Length)
            $Stream.WriteByte(10)
        }
    } finally { $Stream.Dispose() }
}

function Set-ZipTimestamps([string]$Root) {
    $Minimum = [datetime]::new(1980, 1, 1, 0, 0, 0)
    $Maximum = [datetime]::new(2107, 12, 31, 23, 59, 58)
    foreach ($Item in Get-ChildItem -LiteralPath $Root -Recurse -Force) {
        if ($Item.LastWriteTime -lt $Minimum -or $Item.LastWriteTime -gt $Maximum) {
            # Only staged metadata changes; original sources and file bytes stay intact.
            $Item.LastWriteTime = [datetime]::new(2000, 1, 1, 0, 0, 0)
        }
    }
}

$SavedEnvironment = @{}
foreach ($Name in @("PATH", "PKG_CONFIG", "PKG_CONFIG_PATH", "PKG_CONFIG_ALLOW_CROSS", "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER", "LC_ALL")) {
    $SavedEnvironment[$Name] = [Environment]::GetEnvironmentVariable($Name, "Process")
}
Push-Location $RepoRoot
try {
    if ($env:OS -ne "Windows_NT" -or -not [Environment]::Is64BitProcess) { throw "Run this packaging script in 64-bit PowerShell on Windows with MSYS2 UCRT64." }
    if (-not $MsysRoot) {
        $PkgConfig = Get-Command pkg-config.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $PkgConfig) { throw "Pass -MsysRoot with the MSYS2 UCRT64 prefix, or put its pkg-config.exe on PATH." }
        $MsysRoot = Split-Path (Split-Path $PkgConfig.Source -Parent) -Parent
    }
    $MsysRoot = (Resolve-Path -LiteralPath $MsysRoot).Path.TrimEnd('\')
    if ($NativeNoticeRoot) { $NativeNoticeRoot = (Resolve-Path -LiteralPath $NativeNoticeRoot).Path.TrimEnd('\') }
    if ((Split-Path $MsysRoot -Leaf) -ne "ucrt64") { throw "Expected an MSYS2 UCRT64 prefix, got '$MsysRoot'." }
    $MsysBase = Split-Path $MsysRoot -Parent
    $Pacman = Join-Path $MsysBase "usr\bin\pacman.exe"
    $Objdump = Join-Path $MsysRoot "bin\objdump.exe"
    $Strip = Join-Path $MsysRoot "bin\strip.exe"
    $Compiler = Join-Path $MsysRoot "bin\gcc.exe"
    foreach ($Tool in @($Pacman, $Objdump, $Strip, $Compiler, "$MsysRoot\bin\pkg-config.exe", "$MsysRoot\bin\glib-compile-resources.exe")) {
        if (-not (Test-Path -LiteralPath $Tool -PathType Leaf)) { throw "Required build tool is missing: $Tool" }
    }
    $Cargo = (Get-Command cargo.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
    $Rustc = (Get-Command rustc.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
    $Git = (Get-Command git.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source

    # pkg-config's library flags need a space-free prefix. Do not assume 8.3 aliases exist.
    $Fso = New-Object -ComObject Scripting.FileSystemObject
    $ShortMsys = $Fso.GetFolder($MsysRoot).ShortPath
    if (-not $ShortMsys -or $ShortMsys.Contains(' ')) {
        throw "MSYS2 needs a space-free prefix or an existing 8.3 alias for pkg-config. Application/output paths may contain spaces."
    }
    $env:PATH = "$MsysRoot\bin;$env:PATH"
    $env:PKG_CONFIG = "$ShortMsys\bin\pkg-config.exe"
    $env:PKG_CONFIG_PATH = "$ShortMsys\lib\pkgconfig;$ShortMsys\share\pkgconfig"
    $env:PKG_CONFIG_ALLOW_CROSS = "1"
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $Compiler
    $env:LC_ALL = "C"

    if (-not $OutputDirectory) { $OutputDirectory = Join-Path $RepoRoot "dist\windows" }
    $OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
    if (Test-Path -LiteralPath $OutputDirectory) { throw "Output already exists. Pass a new -OutputDirectory to preserve previous artifacts." }
    $SourceRoot = Join-Path $OutputDirectory "source\stickies"
    $BuildRoot = Join-Path $OutputDirectory "build"
    $DistRoot = Join-Path $OutputDirectory "stickies-windows-x86_64"
    $BinDir = Join-Path $DistRoot "bin"
    $ShareDir = Join-Path $DistRoot "share"
    $NoticeDir = Join-Path $OutputDirectory "notices"
    $SymbolsRoot = Join-Path $OutputDirectory "symbols"
    New-Item -ItemType Directory -Path $SourceRoot, $BinDir, $ShareDir, $NoticeDir, $SymbolsRoot | Out-Null

    # Build the exact snapshot we distribute, including the untracked Rust modules.
    # Do not copy the repository, agent files, user data, existing ZIPs or build output.
    $Inputs = @("Cargo.toml", "Cargo.lock", "build.rs", "LICENSE", "README.md", "scripts/package-windows.ps1", "packaging/windows.md", "data/dev.stickies.Stickies.png", "data/tray-icon-64.png", "data/dev.stickies.Stickies.desktop")
    foreach ($Pattern in @("src/*.rs", "assets/*.css", "assets/*.xml", "assets/fonts/*.ttf", "assets/fonts/*-LICENSE.txt", "assets/icons/*.svg", "assets/icons/edge/*.svg", "assets/icons/playful/*.svg", "assets/notebook/*.png", "assets/notebook/*.svg", "migrations/*.sql")) {
        $Inputs += @(Get-ChildItem -Path (Join-Path $RepoRoot $Pattern) -File | ForEach-Object { $_.FullName.Substring($RepoRoot.Length + 1) })
    }
    foreach ($Relative in $Inputs | Sort-Object -Unique) {
        $Source = Join-Path $RepoRoot $Relative
        if ((Get-Item -LiteralPath $Source).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Source input must be a regular file: $Source" }
        $Destination = Join-Path $SourceRoot $Relative
        New-Item -ItemType Directory -Path (Split-Path $Destination -Parent) -Force | Out-Null
        Copy-Item -LiteralPath $Source -Destination $Destination
    }
    Write-Manifest $SourceRoot (Join-Path $OutputDirectory "SOURCE-MANIFEST.sha256")
    Copy-Item -LiteralPath (Join-Path $OutputDirectory "SOURCE-MANIFEST.sha256") -Destination $SourceRoot
    $Revision = (Invoke-Checked $Git @("rev-parse", "HEAD")) -join ""
    $SourceInfo = @(
        "Stickies Windows working-tree snapshot; Git baseline $Revision is not an assertion of a clean checkout.",
        "Target: $Target", "Repository: https://github.com/0atxl/stickies",
        "Matching application source: stickies-windows-x86_64-source.zip, supplied alongside the binary ZIP.",
        "SOURCE-MANIFEST.sha256 identifies the exact application inputs compiled from this snapshot.",
        "Application: MPL-2.0. Embedded fonts, Notebook theme assets and dependencies retain their original notices under licenses/.",
        "Rust sources are identified by Cargo.lock registry versions/checksums; obtain those versions from crates.io.",
        "Native package versions and upstream URLs are recorded in BUILD-INFO.txt and licenses/THIRD-PARTY-NOTICES.txt.",
        "Obtain matching native source packages from https://packages.msys2.org and https://repo.msys2.org/mingw/sources/.",
        "Distributors must keep these instructions, notices and matching source available with the binary download.",
        "This records build inputs, not clean-machine compatibility or binary reproducibility."
    )
    Write-Text (Join-Path $SourceRoot "SOURCE-INFO.txt") $SourceInfo
    Copy-Item -LiteralPath (Join-Path $SourceRoot "SOURCE-INFO.txt") -Destination $DistRoot
    Copy-Item -LiteralPath (Join-Path $SourceRoot "SOURCE-MANIFEST.sha256") -Destination $DistRoot

    Push-Location $SourceRoot
    try {
        # Frozen also prevents network access. Populate the locked Cargo cache separately.
        Invoke-Checked $Cargo @("build", "--release", "--frozen", "--config", 'profile.release.strip="none"', "--bin", "stickies", "--target", $Target, "--target-dir", $BuildRoot) | Out-Host
        $Metadata = ((Invoke-Checked $Cargo @("metadata", "--frozen", "--format-version", "1", "--filter-platform", $Target)) -join "`n") | ConvertFrom-Json
        $Tree = Invoke-Checked $Cargo @("tree", "--frozen", "--target", $Target, "-e", "normal,build", "--prefix", "none", "--format", "{p}")
    } finally { Pop-Location }
    Copy-Item -LiteralPath (Join-Path $BuildRoot "$Target\release\stickies.exe") -Destination $BinDir
    Copy-Item -LiteralPath (Join-Path $BinDir "stickies.exe") -Destination $SymbolsRoot
    Invoke-Checked $Strip @("--strip-all", (Join-Path $BinDir "stickies.exe")) | Out-Host
    Write-Text (Join-Path $SymbolsRoot "README.txt") @(
        "Unstripped Stickies executable for crash investigation; not needed to run the app.",
        "Source commit: $Revision",
        "Runtime executable SHA-256: $((Get-FileHash -LiteralPath (Join-Path $BinDir 'stickies.exe') -Algorithm SHA256).Hash.ToLowerInvariant())"
    )
    Copy-Item -LiteralPath (Join-Path $SourceRoot "LICENSE") -Destination (Join-Path $DistRoot "LICENSE")
    Copy-Item -LiteralPath (Join-Path $SourceRoot "packaging\windows.md") -Destination (Join-Path $DistRoot "README.md")
    New-Item -ItemType Directory -Path (Join-Path $NoticeDir "fonts") | Out-Null
    Copy-Item -Path (Join-Path $SourceRoot "assets\fonts\*-LICENSE.txt") -Destination (Join-Path $NoticeDir "fonts")

    $Selected = [Collections.Generic.HashSet[string]]::new()
    foreach ($Line in $Tree) {
        if ($Line -match '^(\S+) v(\S+)') { [void]$Selected.Add("$($Matches[1]) $($Matches[2])") }
    }
    $RustIndex = @("Enabled Windows Rust normal/build dependencies, including build tools. Not every entry is linked.")
    foreach ($Package in $Metadata.packages | Sort-Object -Property @("name", "version")) {
        if (-not $Package.source -or -not $Selected.Contains("$($Package.name) $($Package.version)")) { continue }
        if (-not $Package.source.StartsWith("registry+")) { throw "Dependency needs source/notice review: $($Package.name)" }
        $Crate = Split-Path $Package.manifest_path -Parent
        $Notices = @(Get-ChildItem -LiteralPath $Crate -File | Where-Object { $_.Name -match '^(license|licence|copying|notice|copyright)' })
        if ($Package.license_file) { $Notices += Get-Item -LiteralPath (Join-Path $Crate $Package.license_file) }
        if ($Notices.Count -eq 0) { throw "Missing original Rust notice: $($Package.name) $($Package.version)" }
        $Folder = Join-Path $NoticeDir "rust\$($Package.name)-$($Package.version)"
        foreach ($Notice in $Notices | Sort-Object FullName -Unique) {
            $Destination = Join-Path $Folder $Notice.FullName.Substring($Crate.Length + 1)
            New-Item -ItemType Directory -Path (Split-Path $Destination -Parent) -Force | Out-Null
            Copy-Item -LiteralPath $Notice.FullName -Destination $Destination
        }
        $RustIndex += "$($Package.name) $($Package.version) | $($Package.license) | $($Package.repository)"
    }
    Write-Text (Join-Path $NoticeDir "rust\INDEX.txt") $RustIndex

    $NativeFiles = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $GeneratedNativeFiles = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    function Copy-NativeFile([string]$Source, [string]$Destination) {
        if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) { throw "Required runtime file is missing: $Source" }
        New-Item -ItemType Directory -Path (Split-Path $Destination -Parent) -Force | Out-Null
        Copy-Item -LiteralPath $Source -Destination $Destination
        [void]$NativeFiles.Add($Source)
    }
    function Copy-NativeTree([string]$Relative) {
        $Root = Join-Path $MsysRoot $Relative
        if (-not (Test-Path -LiteralPath $Root -PathType Container)) { throw "Required runtime directory is missing: $Root" }
        foreach ($File in Get-ChildItem -LiteralPath $Root -File -Recurse) {
            $Part = $File.FullName.Substring($MsysRoot.Length + 1)
            Copy-NativeFile $File.FullName (Join-Path $DistRoot $Part)
        }
    }
    foreach ($Helper in @("gdbus.exe", "gspawn-win64-helper.exe", "gspawn-win64-helper-console.exe")) {
        Copy-NativeFile (Join-Path $MsysRoot "bin\$Helper") (Join-Path $BinDir $Helper)
    }
    # Copy only the SVG and PNG loaders Stickies uses, then generate a clean bundle-relative cache.
    $SourceLoaderRoot = Join-Path $MsysRoot "lib\gdk-pixbuf-2.0"
    $LoaderDlls = @(Get-ChildItem -LiteralPath $SourceLoaderRoot -File -Recurse | Where-Object {
        $_.Name -match '(svg|png).*\.dll$'
    } | Sort-Object FullName)
    foreach ($File in $LoaderDlls) {
        $Part = $File.FullName.Substring($MsysRoot.Length + 1)
        Copy-NativeFile $File.FullName (Join-Path $DistRoot $Part)
    }
    if (-not ($LoaderDlls | Where-Object { $_.Name -match 'svg.*\.dll$' })) { throw "The SVG loader required by Stickies icons is missing." }
    $LoaderRoot = Join-Path $DistRoot "lib\gdk-pixbuf-2.0"
    $QueryLoaders = Join-Path $MsysRoot "bin\gdk-pixbuf-query-loaders.exe"
    foreach ($LoaderDir in @(Get-ChildItem -LiteralPath $LoaderRoot -Directory -Recurse | Where-Object { $_.Name -eq "loaders" })) {
        $BundledModules = @(Get-ChildItem -LiteralPath $LoaderDir.FullName -Filter "*.dll" -File | Sort-Object FullName)
        if ($BundledModules.Count -eq 0) { continue }
        $CachePath = Join-Path $LoaderDir.Parent.FullName "loaders.cache"
        $QueryOutput = Invoke-Checked $QueryLoaders @($BundledModules.FullName)
        $Lines = @($QueryOutput | ForEach-Object {
            if ($_ -match '^"([^"\r\n]+\.dll)"$') {
                $Name = [IO.Path]::GetFileName($Matches[1].Replace('\\', '\'))
                $Module = Join-Path $LoaderDir.FullName $Name
                if (-not (Test-Path -LiteralPath $Module -PathType Leaf)) { throw "Loader cache refers to a missing module: $Name" }
                '"' + $Module.Substring($DistRoot.Length + 1).Replace('\', '\\') + '"'
            } elseif ($_ -match '^# LoaderDir =') {
                '# LoaderDir = bundle-relative paths'
            } else { $_ }
        })
        Write-Text $CachePath $Lines
    }
    # Keep symbolic stock GTK icons available without extracting hundreds of small files.
    # Resource icons use hicolor's standard directories, including symbolic icons.
    $AdwaitaRoot = Join-Path $MsysRoot "share\icons\Adwaita"
    $HicolorIndex = Get-Content -LiteralPath (Join-Path $MsysRoot "share\icons\hicolor\index.theme") -Raw
    $Icons = @(Get-ChildItem -LiteralPath $AdwaitaRoot -File -Recurse | Where-Object {
        $_.Extension -eq ".svg" -and $_.FullName -match '[\\/]symbolic[\\/]'
    } | Sort-Object FullName)
    if ($Icons.Count -eq 0) { throw "Adwaita symbolic icons are missing." }
    $Manifest = [xml]'<gresources><gresource prefix="/dev/stickies/Stickies/native-icons" /></gresources>'
    foreach ($File in $Icons) {
        $Relative = $File.FullName.Substring($AdwaitaRoot.Length + 1).Replace('\', '/')
        $Size = if ($File.Extension -eq ".svg") { "scalable" } else { $Relative.Split('/')[0] }
        $Directory = "$Size/$($Relative.Split('/')[1])"
        if (-not $HicolorIndex.Contains("[$Directory]")) { $Directory = "$Size/actions" }
        $Entry = $Manifest.CreateElement("file")
        $Entry.SetAttribute("alias", "$Directory/$($File.Name)")
        if ($File.Extension -eq ".svg") { $Entry.SetAttribute("compressed", "true") }
        $Entry.InnerText = $Relative
        [void]$Manifest.gresources.gresource.AppendChild($Entry)
        [void]$NativeFiles.Add($File.FullName)
    }
    $IconManifest = Join-Path $OutputDirectory "native-icons.gresource.xml"
    $Manifest.Save($IconManifest)
    Invoke-Checked (Join-Path $MsysRoot "bin\glib-compile-resources.exe") @(
        "--sourcedir=$AdwaitaRoot", "--target=$(Join-Path $ShareDir 'stickies-icons.gresource')", $IconManifest
    ) | Out-Host
    # Cursor fallbacks remain ordinary Win32 resources. Demo-app icons from
    # hicolor and stale icon caches are not copied into the runtime.
    foreach ($Theme in @("Adwaita", "hicolor")) {
        $Relative = "share\icons\$Theme\index.theme"
        Copy-NativeFile (Join-Path $MsysRoot $Relative) (Join-Path $DistRoot $Relative)
    }
    Copy-NativeTree "share\icons\Adwaita\cursors"
    $SchemaRoot = Join-Path $MsysRoot "share\glib-2.0\schemas"
    $SchemaInputs = @(Get-ChildItem -LiteralPath $SchemaRoot -File | Where-Object {
        $_.Name -match '^org\.gtk\..*\.gschema\.(xml|override)$'
    } | Sort-Object FullName)
    if (-not ($SchemaInputs | Where-Object { $_.Name.EndsWith(".gschema.xml") })) {
        throw "org.gtk.* GSettings schema sources are missing; cannot build gschemas.compiled."
    }
    $SchemaStaging = Join-Path $OutputDirectory "schemas-staging"
    New-Item -ItemType Directory -Path $SchemaStaging -Force | Out-Null
    foreach ($Schema in $SchemaInputs) {
        Copy-Item -LiteralPath $Schema.FullName -Destination (Join-Path $SchemaStaging $Schema.Name)
    }
    $TargetSchemaDir = Join-Path $ShareDir "glib-2.0\schemas"
    New-Item -ItemType Directory -Path $TargetSchemaDir -Force | Out-Null
    Invoke-Checked (Join-Path $MsysRoot "bin\glib-compile-schemas.exe") @(
        "--targetdir=$TargetSchemaDir", $SchemaStaging
    ) | Out-Host

    # These are Windows OS libraries/contracts, never arbitrary missing DLLs.
    $SystemDlls = @("advapi32.dll", "bcrypt.dll", "bcryptprimitives.dll", "cfgmgr32.dll", "comctl32.dll", "comdlg32.dll", "crypt32.dll", "d3d11.dll", "d3d12.dll", "dcomp.dll", "dnsapi.dll", "dwmapi.dll", "dwrite.dll", "dxgi.dll", "gdi32.dll", "gdiplus.dll", "hid.dll", "imm32.dll", "iphlpapi.dll", "kernel32.dll", "msimg32.dll", "ntdll.dll", "ole32.dll", "oleaut32.dll", "opengl32.dll", "rpcrt4.dll", "setupapi.dll", "shcore.dll", "shell32.dll", "shlwapi.dll", "user32.dll", "userenv.dll", "usp10.dll", "version.dll", "winmm.dll", "winspool.drv", "ws2_32.dll")
    $Queue = [Collections.Generic.Queue[string]]::new()
    $Visited = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    Get-ChildItem -LiteralPath $DistRoot -File -Recurse | Where-Object { $_.Extension -in @(".exe", ".dll") } | ForEach-Object { $Queue.Enqueue($_.FullName) }
    while ($Queue.Count -gt 0) {
        $Current = $Queue.Dequeue()
        $Headers = Invoke-Checked $Objdump @("-p", $Current)
        if (-not ($Headers -match 'file format pei-x86-64')) { throw "Expected an x86_64 PE binary: $Current" }
        foreach ($Line in $Headers) {
            if ($Line -notmatch 'DLL Name:\s+(\S+)') { continue }
            $DllName = $Matches[1]
            if (-not $Visited.Add($DllName)) { continue }
            if ($DllName -match '^(api|ext)-ms-win-[a-z0-9-]+\.dll$') { continue }
            if ($SystemDlls -contains $DllName) {
                if (-not (Test-Path -LiteralPath (Join-Path "$env:SystemRoot\System32" $DllName))) { throw "Required Windows system library is missing: $DllName" }
                continue
            }
            $SourceDll = Join-Path $MsysRoot "bin\$DllName"
            if (-not (Test-Path -LiteralPath $SourceDll -PathType Leaf)) { throw "Unresolved required dependency '$DllName' imported by '$Current'. It is neither a declared Windows library nor present in MSYS2 UCRT64." }
            $DestinationDll = Join-Path $BinDir $DllName
            Copy-NativeFile $SourceDll $DestinationDll
            $Queue.Enqueue($DestinationDll)
        }
    }

    # Generated caches have no owner. Query the bundled loaders, theme files and schema inputs instead.
    # Any other unowned native file or schema input still stops packaging.
    $NoticeInputs = @($NativeFiles | Where-Object { -not $GeneratedNativeFiles.Contains($_) }) + @($SchemaInputs.FullName)
    $NativePaths = @($NoticeInputs | Sort-Object -Unique | ForEach-Object { "/ucrt64/" + $_.Substring($MsysRoot.Length + 1).Replace('\', '/') })
    $Packages = [Collections.Generic.HashSet[string]]::new()
    for ($Offset = 0; $Offset -lt $NativePaths.Count; $Offset += 32) {
        $Last = [Math]::Min($Offset + 31, $NativePaths.Count - 1)
        foreach ($Owner in (Invoke-Checked $Pacman (@("-Qqo") + $NativePaths[$Offset..$Last]))) { [void]$Packages.Add($Owner) }
    }
    $NativeIndex = @("Original notices for every MSYS2 package owning a bundled native binary/resource or contributing schema input.")
    $PackageVersions = @()
    foreach ($Package in $Packages | Sort-Object) {
        $PackageVersions += Invoke-Checked $Pacman @("-Q", $Package)
        $NativeIndex += Invoke-Checked $Pacman @("-Qi", $Package)
        $Paths = Invoke-Checked $Pacman @("-Qlq", $Package)
        $Folder = Join-Path $NoticeDir "native\$Package"
        $Count = 0
        foreach ($Path in $Paths) {
            if ($Path -notmatch '^/ucrt64/share/licenses/(.+[^/])$') { continue }
            $Part = $Matches[1]
            $Source = Join-Path $MsysBase $Path.TrimStart('/')
            if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) { continue }
            $Destination = Join-Path $Folder $Part
            New-Item -ItemType Directory -Path (Split-Path $Destination -Parent) -Force | Out-Null
            Copy-Item -LiteralPath $Source -Destination $Destination
            $Count++
        }
        if ($NativeNoticeRoot) {
            $Supplement = Join-Path $NativeNoticeRoot $Package
            if (Test-Path -LiteralPath $Supplement -PathType Container) {
                foreach ($File in Get-ChildItem -LiteralPath $Supplement -File -Recurse) {
                    $Destination = Join-Path $Folder ("supplement/" + $File.FullName.Substring($Supplement.Length + 1))
                    New-Item -ItemType Directory -Path (Split-Path $Destination -Parent) -Force | Out-Null
                    Copy-Item -LiteralPath $File.FullName -Destination $Destination
                    $Count++
                }
            }
        }
        if ($Count -eq 0) { throw "Missing original native notices for '$Package'. Supply its original notices in a '$Package' child directory under -NativeNoticeRoot; no substitute licence is generated." }
        $NativeIndex += "Notices: licenses/THIRD-PARTY-NOTICES.txt, original paths native/$Package", ""
    }
    Write-Text (Join-Path $NoticeDir "native\INDEX.txt") $NativeIndex
    Write-NoticeBundle $NoticeDir (Join-Path $DistRoot "licenses\THIRD-PARTY-NOTICES.txt")
    Copy-Item -LiteralPath (Join-Path $DistRoot "LICENSE") -Destination $SymbolsRoot
    Copy-Item -LiteralPath (Join-Path $DistRoot "licenses\THIRD-PARTY-NOTICES.txt") -Destination $SymbolsRoot
    $BuildInfo = @("UTC build time: $([DateTime]::UtcNow.ToString('o'))", "Target: $Target", "Command: cargo build --release --frozen --config profile.release.strip=`"none`" --bin stickies --target $Target --target-dir <output>/build", "MSYS2 prefix: $MsysRoot", "Windows: $([Environment]::OSVersion.VersionString)")
    $BuildInfo += Invoke-Checked $Rustc @("--version", "--verbose")
    $BuildInfo += Invoke-Checked $Cargo @("--version")
    $BuildInfo += Invoke-Checked $Compiler @("--version")
    $BuildInfo += Invoke-Checked $Objdump @("--version")
    $BuildInfo += "RUSTFLAGS: $env:RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS: $env:CARGO_ENCODED_RUSTFLAGS"
    $BuildInfo += $PackageVersions
    $BuildInfo += "ZIP timestamps: staged entries outside 1980-01-01 through 2107-12-31 23:59:58 use 2000-01-01; file bytes are unchanged."
    $BuildInfo += "Runtime stickies.exe: strip --strip-all; unstripped executable is in the separate symbols ZIP."
    $BuildInfo += "Stock Adwaita icons: $($Icons.Count) symbolic SVGs in share/stickies-icons.gresource; cursors remain external."
    $BuildInfo += "Generated native caches (loaders.cache for SVG/PNG loaders and gschemas.compiled for org.gtk.* schemas); package ownership comes from bundled loader DLLs, icon theme files and the schema inputs below:"
    $BuildInfo += @($GeneratedNativeFiles | Sort-Object | ForEach-Object { "/ucrt64/" + $_.Substring($MsysRoot.Length + 1).Replace('\', '/') })
    $BuildInfo += "GSettings compiler inputs, SHA-256 and path relative to the MSYS2 prefix:"
    foreach ($Schema in $SchemaInputs) {
        $BuildInfo += "{0}  {1}" -f (Get-FileHash -LiteralPath $Schema.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $Schema.FullName.Substring($MsysRoot.Length + 1).Replace('\', '/')
    }
    Write-Text (Join-Path $DistRoot "BUILD-INFO.txt") $BuildInfo

    $SourceZip = Join-Path $OutputDirectory "stickies-windows-x86_64-source.zip"
    $BinaryZip = Join-Path $OutputDirectory "stickies-windows-x86_64.zip"
    $SymbolsZip = Join-Path $OutputDirectory "stickies-windows-x86_64-symbols.zip"
    Set-ZipTimestamps $SourceRoot
    Compress-Archive -Path "$SourceRoot\*" -DestinationPath $SourceZip
    # Record the source archive checksum in the binary bundle before hashing it.
    $SourceChecksum = "{0}  {1}" -f (Get-FileHash -LiteralPath $SourceZip -Algorithm SHA256).Hash.ToLowerInvariant(), (Split-Path $SourceZip -Leaf)
    Write-Text (Join-Path $DistRoot "SOURCE-ARCHIVE.sha256") @($SourceChecksum)
    Copy-Item -LiteralPath (Join-Path $DistRoot "SOURCE-ARCHIVE.sha256") -Destination $SymbolsRoot
    Write-Manifest $DistRoot (Join-Path $OutputDirectory "BUNDLE-MANIFEST.sha256")
    Copy-Item -LiteralPath (Join-Path $OutputDirectory "BUNDLE-MANIFEST.sha256") -Destination $DistRoot
    Set-ZipTimestamps $DistRoot
    Compress-Archive -Path "$DistRoot\*" -DestinationPath $BinaryZip
    Set-ZipTimestamps $SymbolsRoot
    Compress-Archive -Path "$SymbolsRoot\*" -DestinationPath $SymbolsZip
    $BinaryChecksum = "{0}  {1}" -f (Get-FileHash -LiteralPath $BinaryZip -Algorithm SHA256).Hash.ToLowerInvariant(), (Split-Path $BinaryZip -Leaf)
    $SymbolsChecksum = "{0}  {1}" -f (Get-FileHash -LiteralPath $SymbolsZip -Algorithm SHA256).Hash.ToLowerInvariant(), (Split-Path $SymbolsZip -Leaf)
    Write-Text (Join-Path $OutputDirectory "SHA256SUMS") @($SourceChecksum, $BinaryChecksum, $SymbolsChecksum)
    Write-Host "Distribute runtime/source ZIPs and SHA256SUMS; retain the optional symbols ZIP from $OutputDirectory"
} finally {
    Pop-Location
    foreach ($Name in $SavedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($Name, $SavedEnvironment[$Name], "Process")
    }
}
