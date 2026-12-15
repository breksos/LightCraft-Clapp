# Draws the clapp's icon and banner (assets/icon.png, assets/banner.png). Run it again after changing the drawing.
# Original artwork: photo prints of a plain landscape, and the sliders that develop them.
Add-Type -AssemblyName System.Drawing
$assets = Join-Path $PSScriptRoot 'assets'
[void][IO.Directory]::CreateDirectory($assets)

function New-Color([string]$hex, [int]$alpha = 255) { [Drawing.Color]::FromArgb($alpha, [Drawing.ColorTranslator]::FromHtml($hex)) }

function New-RoundRect([single]$x, [single]$y, [single]$w, [single]$h, [single]$r) {
    $p = New-Object Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90); $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90); $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure(); , $p
}

function Add-Shape($g, $path, $color) { $b = New-Object Drawing.SolidBrush $color; $g.FillPath($b, $path); $b.Dispose(); $path.Dispose() }

function New-Gradient([single]$x0, [single]$y0, [single]$x1, [single]$y1, $from, $to) {
    New-Object Drawing.Drawing2D.LinearGradientBrush (New-Object Drawing.PointF $x0, $y0), (New-Object Drawing.PointF $x1, $y1), $from, $to
}

function New-Points([single]$s, $pairs) {
    [Drawing.PointF[]]($pairs | ForEach-Object { New-Object Drawing.PointF ($_[0] * $s), ($_[1] * $s) })
}

# A print, 120 x 100 units, at scale $s with its top left at the origin: sky, sun and two hills.
function Add-Print($g, [single]$s, [string]$top, [string]$low, [string]$far, [string]$near) {
    foreach ($i in 8..1) { Add-Shape $g (New-RoundRect (-$i * $s * .5) ($i * $s * .7) ((120 + $i) * $s) ((100 + $i) * $s) (10 * $s)) (New-Color '#05070F' 10) }
    Add-Shape $g (New-RoundRect 0 0 (120 * $s) (100 * $s) (9 * $s)) (New-Color '#FFFFFF')
    $state = $g.Save()
    $window = New-RoundRect (8 * $s) (8 * $s) (104 * $s) (84 * $s) (4 * $s)
    $g.SetClip($window); $window.Dispose()
    $sky = New-Gradient 0 (7 * $s) 0 (66 * $s) (New-Color $top) (New-Color $low)
    $sky.WrapMode = 'TileFlipXY'
    $g.FillRectangle($sky, 8 * $s, 8 * $s, 104 * $s, 84 * $s); $sky.Dispose()
    $sun = New-Object Drawing.SolidBrush (New-Color '#FFF2C2')
    $g.FillEllipse($sun, 68 * $s, 24 * $s, 24 * $s, 24 * $s); $sun.Dispose()
    $b = New-Object Drawing.SolidBrush (New-Color $far)
    $g.FillPolygon($b, (New-Points $s @((8, 68), (30, 46), (46, 60), (68, 40), (112, 72), (112, 92), (8, 92)))); $b.Dispose()
    $b = New-Object Drawing.SolidBrush (New-Color $near)
    $g.FillPolygon($b, (New-Points $s @((8, 92), (8, 76), (34, 62), (62, 80), (84, 68), (112, 84), (112, 92)))); $b.Dispose()
    $g.Restore($state)
}

# Two develop sliders, at scale $s with their top left at the origin: a track, its filled part and the knob.
function Add-Sliders($g, [single]$s) {
    $y = 0
    foreach ($at in 78, 40) {
        Add-Shape $g (New-RoundRect 0 ($y * $s) (120 * $s) (6 * $s) (3 * $s)) (New-Color '#FFFFFF' 80)
        Add-Shape $g (New-RoundRect 0 ($y * $s) ($at * $s) (6 * $s) (3 * $s)) (New-Color '#FFB454')
        $knob = New-Object Drawing.SolidBrush (New-Color '#FFFFFF')
        $g.FillEllipse($knob, ($at - 8) * $s, ($y - 5) * $s, 16 * $s, 16 * $s); $knob.Dispose()
        $y += 24
    }
}

function New-Canvas([int]$w, [int]$h) {
    $bmp = New-Object Drawing.Bitmap $w, $h
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'; $g.PixelOffsetMode = 'HighQuality'
    $bmp, $g
}

# The icon: a full-bleed rounded tile.
$bmp, $g = New-Canvas 1024 1024
$back = New-RoundRect 0 0 1024 1024 230
$fill = New-Gradient 0 0 1024 1024 (New-Color '#2B3A55') (New-Color '#0E1220')
$g.FillPath($fill, $back)
$g.TranslateTransform(172, 150); Add-Print $g 5.67 '#3D6FD6' '#FF9E6D' '#6B4E86' '#2C2F52'
$g.ResetTransform(); $g.TranslateTransform(212, 780); Add-Sliders $g 5.0
$g.Dispose(); $bmp.Save((Join-Path $assets 'icon.png')); $bmp.Dispose()

# The banner: quiet on the left, where the launcher writes the name.
$bmp, $g = New-Canvas 3440 512
$fill = New-Gradient 0 0 3440 0 (New-Color '#0E1220') (New-Color '#33476B')
$g.FillRectangle($fill, 0, 0, 3440, 512)
$prints = @(
    @(1500, 130, -9, 2.4, '#4E8FD0', '#CFE3EE', '#5E7F73', '#2F4A3F'),
    @(1850, 70, 6, 2.9, '#3D6FD6', '#FF9E6D', '#6B4E86', '#2C2F52'),
    @(2260, 56, -5, 3.4, '#26305F', '#E86A7A', '#4A3560', '#1E1F38'),
    @(2720, 84, 7, 2.9, '#6FA8DC', '#F6E3B4', '#B98A55', '#6E4E34')
)
foreach ($p in $prints) {
    $g.ResetTransform(); $g.TranslateTransform($p[0], $p[1]); $g.RotateTransform($p[2]); Add-Print $g $p[3] $p[4] $p[5] $p[6] $p[7]
}
$g.ResetTransform(); $g.TranslateTransform(3170, 200); Add-Sliders $g 1.7
$g.Dispose(); $bmp.Save((Join-Path $assets 'banner.png')); $bmp.Dispose()
