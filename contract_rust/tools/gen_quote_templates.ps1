param([string]$Dir = 'D:\Download\ContractForge\contract_rust\assets\default_templates')
$ErrorActionPreference = 'Stop'
Add-Type -A System.IO.Compression
Add-Type -A System.IO.Compression.FileSystem
$utf8 = New-Object System.Text.UTF8Encoding($false)

function Esc([string]$t) { $t.Replace('&', '&amp;').Replace('<', '&lt;').Replace('>', '&gt;') }
function Rn([string]$text, [int]$sz, [bool]$b = $false, [bool]$i = $false, [bool]$caps = $false) {
    $rpr = '<w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman"/>'
    if ($b) { $rpr += '<w:b/>' } else { $rpr += '<w:b w:val="0"/>' }
    if ($i) { $rpr += '<w:i/>' } else { $rpr += '<w:i w:val="0"/>' }
    if ($caps) { $rpr += '<w:caps/>' }
    $rpr += "<w:sz w:val=`"$sz`"/>"
    "<w:r><w:rPr>$rpr</w:rPr><w:t xml:space=`"preserve`">$(Esc $text)</w:t></w:r>"
}
function Pa([string]$runs, [string]$jc = '', [int]$after = 80, [int]$before = 0, [bool]$keep = $false) {
    $ppr = ''
    if ($keep) { $ppr += '<w:keepNext/>' }
    $ppr += "<w:spacing w:before=`"$before`" w:after=`"$after`"/>"
    if ($jc) { $ppr += "<w:jc w:val=`"$jc`"/>" }
    "<w:p><w:pPr>$ppr</w:pPr>$runs</w:p>"
}
$mar = '<w:tcMar><w:top w:w="45" w:type="dxa"/><w:start w:w="45" w:type="dxa"/><w:bottom w:w="45" w:type="dxa"/><w:end w:w="45" w:type="dxa"/></w:tcMar>'
function Cell([int]$w, [string]$paras) {
    "<w:tc><w:tcPr><w:tcW w:type=`"dxa`" w:w=`"$w`"/>$mar<w:vAlign w:val=`"center`"/></w:tcPr>$paras</w:tc>"
}

# Bảng giá 8 cột: STT | Hàng hóa, dịch vụ | Số cơ sở | Số tháng | Đơn giá chưa VAT | VAT | Đơn giá có VAT | Thành tiền sau VAT
function PriceTable([int[]]$w, [int]$sz) {
    $total = ($w | Measure-Object -Sum).Sum
    $grid = ($w | ForEach-Object { "<w:gridCol w:w=`"$_`"/>" }) -join ''
    $tbl = "<w:tbl><w:tblPr><w:tblStyle w:val=`"TableGrid`"/><w:tblW w:type=`"dxa`" w:w=`"$total`"/><w:jc w:val=`"center`"/><w:tblLayout w:type=`"fixed`"/><w:tblLook w:firstColumn=`"1`" w:firstRow=`"1`" w:lastColumn=`"0`" w:lastRow=`"0`" w:noHBand=`"0`" w:noVBand=`"1`" w:val=`"04A0`"/></w:tblPr><w:tblGrid>$grid</w:tblGrid>"
    $hp = { param($a, $b2)
        $runs = Rn $a $sz $true
        if ($b2) { $runs += '<w:br/>' + (Rn $b2 $sz $false) }
        Pa $runs 'center' 40
    }
    $head = @(
        (& $hp 'STT' ''), (& $hp 'Hàng hóa, dịch vụ' ''), (& $hp 'Số cơ sở' ''), (& $hp 'Số tháng' ''),
        (& $hp 'Đơn giá chưa VAT' '1 cơ sở /tháng'), (& $hp 'VAT' ''),
        (& $hp 'Đơn giá có VAT' '1 cơ sở /tháng'), (& $hp 'Thành tiền sau VAT (VNĐ)' '')
    )
    $tbl += '<w:tr><w:trPr><w:cantSplit/><w:tblHeader/></w:trPr>'
    for ($k = 0; $k -lt 8; $k++) { $tbl += Cell $w[$k] $head[$k] }
    $tbl += '</w:tr>'
    $keys = @('{{ITEM_NO}}', '{{ITEM_NAME}}', '{{ITEM_QTY}}', '{{ITEM_PERIODS}}', '{{ITEM_PRICE}}', '{{ITEM_VAT_RATE}}', '{{ITEM_PRICE_VAT}}', '{{ITEM_AMOUNT_TOTAL}}')
    $jcs = @('', '', 'right', 'right', 'right', 'right', 'right', 'right')
    $boldLast = @($false, $false, $false, $false, $false, $false, $false, $true)
    $tbl += '<w:tr><w:trPr><w:cantSplit/></w:trPr>'
    for ($k = 0; $k -lt 8; $k++) { $tbl += Cell $w[$k] (Pa (Rn $keys[$k] $sz $boldLast[$k]) $jcs[$k] 40) }
    $tbl += '</w:tr><w:tr><w:trPr><w:cantSplit/></w:trPr>'
    for ($k = 0; $k -lt 8; $k++) {
        $inner = ''
        if ($k -eq 1) { $inner = Rn 'CỘNG' $sz $true }
        if ($k -eq 7) { $inner = Rn '{{TOTAL_AMOUNT}}' $sz $true }
        $tbl += Cell $w[$k] (Pa $inner $(if ($k -eq 7) { 'right' } else { '' }) 40)
    }
    $tbl + '</w:tr></w:tbl>'
}

function IntroPara([int]$sz) { Pa (Rn '{{QUOTE_INTRO}}' $sz) 'both' 80 }
function FormulaPara([int]$sz) {
    (Pa (Rn 'Ghi chú: Thành tiền = Đơn giá có VAT * Số cơ sở * Số tháng' $sz) '' 40) +
    (Pa (Rn 'Ghi chú thêm: {{?QUOTE_NOTE}}' $sz) '' 80)
}

function Set-DocumentXml([string]$file, [string]$xml) {
    $path = Join-Path $Dir $file
    $zip = [IO.Compression.ZipFile]::Open($path, 'Update')
    try {
        $zip.GetEntry('word/document.xml').Delete()
        $entry = $zip.CreateEntry('word/document.xml', 'Optimal')
        $s = $entry.Open()
        $bytes = $utf8.GetBytes($xml)
        $s.Write($bytes, 0, $bytes.Length); $s.Dispose()
    } finally { $zip.Dispose() }
}
function Get-DocumentXml([string]$file) {
    $zip = [IO.Compression.ZipFile]::OpenRead((Join-Path $Dir $file))
    try {
        $r = New-Object IO.StreamReader($zip.GetEntry('word/document.xml').Open(), $utf8)
        $x = $r.ReadToEnd(); $r.Close(); $x
    } finally { $zip.Dispose() }
}

# ---------- Mẫu 2: formal (theo ảnh mẫu) ----------
$xml = Get-DocumentXml 'sample_quote_formal.docx'
$sect = [regex]::Match($xml, '<w:sectPr.*?</w:sectPr>', 'Singleline').Value -replace '<w:footerReference[^>]*/>', ''
$head = $xml.Substring(0, $xml.IndexOf('<w:body>') + 8)
$dot = '<w:{0} w:val="dotted" w:sz="4" w:space="0" w:color="000000"/>'
$borders = '<w:tblBorders>' + (('top', 'left', 'bottom', 'right', 'insideV' | ForEach-Object { $dot -f $_ }) -join '') + '</w:tblBorders>'
$headerBox = "<w:tbl><w:tblPr><w:tblW w:type=`"dxa`" w:w=`"9638`"/><w:jc w:val=`"center`"/>$borders<w:tblLayout w:type=`"fixed`"/></w:tblPr><w:tblGrid><w:gridCol w:w=`"6900`"/><w:gridCol w:w=`"2738`"/></w:tblGrid><w:tr><w:trPr><w:cantSplit/></w:trPr>" +
    (Cell 6900 ((Pa (Rn '{{QUOTE_ISSUER_NAME}}' 22 $true $false $true) '' 40) + (Pa (Rn '{{QUOTE_ISSUER_ADDRESS}}' 20 $true) '' 40) + (Pa (Rn 'MST: {{QUOTE_ISSUER_TAX_CODE}}' 20 $true) '' 40))) +
    (Cell 2738 ((Pa (Rn 'Số: {{QUOTE_NUMBER}}' 21 $true) '' 40) + (Pa (Rn 'Ngày: {{QUOTE_DATE}}' 21 $true) '' 40))) +
    '</w:tr></w:tbl>'
$body = $headerBox
$body += Pa (Rn 'BÁO GIÁ' 40 $true) 'center' 20 240 $true
$body += Pa (Rn '{{QUOTE_SUBJECT}}' 32 $true) 'center' 240 0 $true
$body += Pa ((Rn 'Kính gửi: ' 23 $true) + (Rn '{{PARTY_A_NAME}}' 23)) '' 40
$body += Pa (Rn 'Địa chỉ: {{?PARTY_A_ADDRESS}}' 23) '' 40
$body += Pa (Rn 'Mã số thuế: {{?PARTY_A_TAX_CODE}}' 23) '' 40
$body += Pa (Rn 'Người liên hệ: {{?PARTY_A_CONTACT_NAME}}' 23) '' 40
$body += Pa (Rn 'Kính gửi Quý khách hàng, chúng tôi trân trọng gửi nội dung chào giá dưới đây.' 23) '' 80
$body += IntroPara 23
$body += Pa (Rn 'Danh mục chào giá' 23 $true) '' 60 0 $true
$body += PriceTable @(560, 2000, 700, 700, 1350, 620, 1350, 2358) 21
$body += Pa '' '' 0
$body += FormulaPara 20
$body += Pa (Rn 'Bằng chữ: {{AMOUNT_TEXT}}' 22 $false $true) '' 80
$body += Pa (Rn 'Báo giá có hiệu lực đến ngày {{?QUOTE_VALID_UNTIL}}.' 22) '' 80
$body += Pa (Rn 'Trân trọng.' 23) '' 120
$body += Pa (Rn '{{QUOTE_PLACE}}, ngày {{QUOTE_DATE}}' 23 $false $true) 'right' 40 0 $true
$body += Pa (Rn '{{QUOTE_ISSUER_NAME}}' 23 $true $false $true) 'right' 40 0 $true
$body += Pa (Rn '{{?QUOTE_ISSUER_REPRESENTATIVE}}' 23 $true) 'right' 0 960
Set-DocumentXml 'sample_quote_formal.docx' ($head + $body + $sect + '</w:body></w:document>')

# ---------- 4 mẫu còn lại: thay bảng giá, thêm giới thiệu và công thức ----------
$cfg = @{
    'sample_quote_compact.docx'   = @{ w = @(560, 2200, 720, 720, 1400, 640, 1400, 2338); sz = 19; intro = 19 }
    'sample_quote_landscape.docx' = @{ w = @(700, 4000, 1100, 1100, 2100, 900, 2100, 3138); sz = 21; intro = 21 }
    'sample_quote_features.docx'  = @{ w = @(560, 2000, 700, 700, 1350, 620, 1350, 2358); sz = 20; intro = 21 }
    'sample_quote_terms.docx'     = @{ w = @(560, 2000, 700, 700, 1350, 620, 1350, 2358); sz = 20; intro = 21 }
}
foreach ($file in $cfg.Keys) {
    $c = $cfg[$file]
    $xml = Get-DocumentXml $file
    $tables = [regex]::Matches($xml, '<w:tbl>.*?</w:tbl>', 'Singleline')
    $priceTbl = $tables | Where-Object { $_.Value.Contains('{{ITEM_NO}}') }
    if (@($priceTbl).Count -ne 1) { throw "$file : không tìm thấy bảng giá" }
    $start = $priceTbl.Index
    $xml = $xml.Substring(0, $start) + (PriceTable $c.w $c.sz) + $xml.Substring($start + $priceTbl.Length)
    if (-not $xml.Contains('{{QUOTE_INTRO}}')) {
        $hp = $xml.LastIndexOf('<w:p>', $start)
        $xml = $xml.Substring(0, $hp) + (IntroPara $c.intro) + $xml.Substring($hp)
    }
    $note = [regex]::Match($xml, '<w:p>(?:(?!</w:p>).)*Ghi chú: \{\{QUOTE_NOTE\}\}.*?</w:p>', 'Singleline')
    if ($note.Success) {
        $xml = $xml.Substring(0, $note.Index) + (FormulaPara 19) + $xml.Substring($note.Index + $note.Length)
    }
    Set-DocumentXml $file $xml
}
'done'
