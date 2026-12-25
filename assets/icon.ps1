$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationCore, WindowsBase
$svg = ([xml](Get-Content -Raw assets/fingerprint.svg)).svg
$x, $y, $width, $height = [double[]]($svg.viewBox -split ' ')
$geometry = [Windows.Media.Geometry]::Parse($svg.g.path.d -join ' ')
$pen = [Windows.Media.Pen]::new([Windows.Media.Brushes]::Silver, [double]$svg.g.'stroke-width')
$pen.StartLineCap = $pen.EndLineCap = 'Round'

# Emit aligned Win32 .res records directly; no separate SDK resource compiler required.
function Write-Resource([int]$type, [int]$id, [byte[]]$data) {
    $res.Write($data.Length)
    $res.Write(32)
    $res.Write([uint16]65535)
    $res.Write([uint16]$type)
    $res.Write([uint16]65535)
    $res.Write([uint16]$id)
    $res.Write([byte[]]::new(16))
    $res.Write($data)
    $res.Write([byte[]]::new((4 - $data.Length % 4) % 4))
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 96, 128, 256
$res = [IO.BinaryWriter]::new([IO.File]::Create((Join-Path $env:OUT_DIR 'fingerprint.res')))
$group = [IO.BinaryWriter]::new([IO.MemoryStream]::new())
try {
    Write-Resource 0 0 @()
    $group.Write([uint16]0)
    $group.Write([uint16]1)
    $group.Write([uint16]$sizes.Count)
    $id = 0
    foreach ($size in $sizes) {
        $id++
        $visual = [Windows.Media.DrawingVisual]::new()
        $dc = $visual.RenderOpen()
        $dc.PushTransform([Windows.Media.ScaleTransform]::new($size / $width, $size / $height))
        $dc.PushTransform([Windows.Media.TranslateTransform]::new(-$x, -$y))
        $dc.DrawGeometry($null, $pen, $geometry)
        $dc.Close()
        $bitmap = [Windows.Media.Imaging.RenderTargetBitmap]::new($size, $size, 96, 96, [Windows.Media.PixelFormats]::Pbgra32)
        $bitmap.Render($visual)
        $png = [Windows.Media.Imaging.PngBitmapEncoder]::new()
        $png.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($bitmap))
        $stream = [IO.MemoryStream]::new()
        $png.Save($stream)
        Write-Resource 3 $id $stream.ToArray()

        # GRPICONDIRENTRY uses zero to represent a 256-pixel dimension.
        $group.Write([byte]($size % 256))
        $group.Write([byte]($size % 256))
        $group.Write([uint16]0)
        $group.Write([uint16]1)
        $group.Write([uint16]32)
        $group.Write([int]$stream.Length)
        $group.Write([uint16]$id)
        $stream.Dispose()
    }
    Write-Resource 14 1 $group.BaseStream.ToArray()
} finally {
    $group.Dispose()
    $res.Dispose()
}
