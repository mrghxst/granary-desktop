# Writes 60 synthetic posters (300x450 JPEG) into posters/ for the native UI test. Needs ffmpeg on PATH. Idempotent.
$ErrorActionPreference = 'Stop'
$dir = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) 'posters'
New-Item -ItemType Directory -Force $dir | Out-Null
foreach ($i in 1..60) {
    $out = Join-Path $dir ('p{0:D2}.jpg' -f $i)
    if (Test-Path $out) { continue }
    $vf = "geq=r='128+100*sin((X+Y*0.5)/60+$i)':g='90+80*sin((Y)/70+$i*0.7)':b='140+100*cos((X-Y)/90+$i*1.3)'," +
        "drawtext=fontfile='C\:/Windows/Fonts/segoeuib.ttf':text='Title $i':fontcolor=white:fontsize=34:x=(w-text_w)/2:y=h-90:shadowx=2:shadowy=2"
    & ffmpeg -loglevel error -y -f lavfi -i 'color=c=black:s=300x450' -vf $vf -frames:v 1 -q:v 3 $out
}
"posters: $((Get-ChildItem $dir -Filter *.jpg).Count)"
