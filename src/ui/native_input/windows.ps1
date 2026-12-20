$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = New-Object System.Text.UTF8Encoding($false)
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$request = [Console]::In.ReadToEnd() | ConvertFrom-Json
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()
$form = New-Object System.Windows.Forms.Form
$form.Text = $request.title
$form.StartPosition = 'CenterScreen'
$form.FormBorderStyle = 'FixedDialog'
$form.MinimizeBox = $false
$form.MaximizeBox = $false
$form.AutoScaleMode = 'Dpi'
$form.ClientSize = New-Object System.Drawing.Size(520, 174)
$form.Font = New-Object System.Drawing.Font('Microsoft YaHei UI', 10)
$label = New-Object System.Windows.Forms.Label
$label.Text = $request.prompt
$label.SetBounds(16, 16, 488, 46)
$label.TabIndex = 0
$field = New-Object System.Windows.Forms.TextBox
$field.Text = $request.value
$field.MaxLength = $request.max_chars
$field.AccessibleName = $request.prompt
$field.SetBounds(16, 68, 488, 28)
$field.TabIndex = 1
if ($request.numeric) {
    $field.Add_KeyPress({
        if (-not [char]::IsControl($_.KeyChar) -and -not [char]::IsDigit($_.KeyChar)) { $_.Handled = $true }
    })
}
$ok = New-Object System.Windows.Forms.Button
$ok.Text = $request.confirm
$ok.DialogResult = 'OK'
$ok.SetBounds(312, 122, 92, 34)
$ok.TabIndex = 2
$cancel = New-Object System.Windows.Forms.Button
$cancel.Text = '取消'
$cancel.DialogResult = 'Cancel'
$cancel.SetBounds(412, 122, 92, 34)
$cancel.TabIndex = 3
$form.Controls.AddRange(@($label, $field, $ok, $cancel))
$form.AcceptButton = $ok
$form.CancelButton = $cancel
$form.Add_Shown({ $field.Focus(); $field.SelectAll() })
$accepted = $form.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK
@{accepted=$accepted; value=$field.Text} | ConvertTo-Json -Compress
$form.Dispose()
