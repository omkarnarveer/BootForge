// wue.rs — Exact Rufus Windows User Experience (autounattend.xml) generator
use crate::models::WueOptions;
use crate::win32::run_powershell;

fn esc_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

pub fn generate_autounattend_xml(o: &WueOptions) -> String {
    let raw_user = if o.local_username.trim().is_empty() { "Admin" } else { o.local_username.trim() };
    let clean_user: String = raw_user.chars().filter(|c| !"\\/:*?\"<>|+=;,[]".contains(*c)).take(20).collect();
    let user = esc_xml(if clean_user.is_empty() { "Admin" } else { &clean_user });

    let (culture, tz) = if o.match_regional {
        if let Ok((0, out)) = run_powershell("(Get-Culture).Name + '|' + (Get-TimeZone).Id") {
            let line = out.lines().last().unwrap_or("en-US|UTC");
            let mut it = line.splitn(2, '|');
            (esc_xml(it.next().unwrap_or("en-US").trim()), esc_xml(it.next().unwrap_or("UTC").trim()))
        } else { ("en-US".to_string(), "UTC".to_string()) }
    } else { ("en-US".to_string(), "UTC".to_string()) };

    let mut s = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<unattend xmlns=\"urn:schemas-microsoft-com:unattend\" xmlns:wcm=\"http://schemas.microsoft.com/WMIConfig/2002/State\">\r\n");

    // windowsPE pass
    s.push_str("  <settings pass=\"windowsPE\">\r\n    <component name=\"Microsoft-Windows-International-Core-WinPE\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\">\r\n");
    if o.match_regional {
        s.push_str(&format!("      <SetupUILanguage><UILanguage>{}</UILanguage></SetupUILanguage><InputLocale>{}</InputLocale><SystemLocale>{}</SystemLocale><UILanguage>{}</UILanguage><UserLocale>{}</UserLocale>\r\n", culture, culture, culture, culture, culture));
    } else {
        s.push_str("      <SetupUILanguage><UILanguage>en-US</UILanguage></SetupUILanguage>\r\n");
    }
    s.push_str("    </component>\r\n    <component name=\"Microsoft-Windows-Setup\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\">\r\n");
    if o.skip_eula { s.push_str("      <UserData><AcceptEula>true</AcceptEula></UserData>\r\n"); }
    if o.bypass_hw {
        s.push_str("      <RunSynchronous>\r\n");
        for (i, key) in ["BypassTPMCheck", "BypassSecureBootCheck", "BypassRAMCheck", "BypassCPUCheck", "BypassStorageCheck"].iter().enumerate() {
            s.push_str(&format!("        <RunSynchronousCommand wcm:action=\"add\"><Order>{}</Order><Path>reg add HKLM\\SYSTEM\\Setup\\LabConfig /v {} /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>\r\n", i + 1, key));
        }
        s.push_str("      </RunSynchronous>\r\n");
    }
    s.push_str("    </component>\r\n  </settings>\r\n");

    // specialize pass
    s.push_str("  <settings pass=\"specialize\">\r\n");
    if o.bypass_nro || o.create_local || o.disable_bitlocker || o.disable_telemetry {
        s.push_str("    <component name=\"Microsoft-Windows-Deployment\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\"><RunSynchronous>\r\n");
        let mut ord = 1;
        if o.bypass_nro || o.create_local {
            s.push_str(&format!("      <RunSynchronousCommand wcm:action=\"add\"><Order>{}</Order><Path>reg add HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\OOBE /v BypassNRO /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>\r\n", ord));
            ord += 1;
        }
        if o.disable_bitlocker {
            s.push_str(&format!("      <RunSynchronousCommand wcm:action=\"add\"><Order>{}</Order><Path>reg add HKLM\\SYSTEM\\CurrentControlSet\\Control\\BitLocker /v PreventDeviceEncryption /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>\r\n", ord));
            ord += 1;
        }
        if o.disable_telemetry {
            s.push_str(&format!("      <RunSynchronousCommand wcm:action=\"add\"><Order>{}</Order><Path>reg add HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\DataCollection /v AllowTelemetry /t REG_DWORD /d 0 /f</Path></RunSynchronousCommand>\r\n", ord));
        }
        s.push_str("    </RunSynchronous></component>\r\n");
    }
    if o.match_regional {
        s.push_str(&format!("    <component name=\"Microsoft-Windows-Shell-Setup\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\"><TimeZone>{}</TimeZone></component>\r\n", tz));
    }
    s.push_str("  </settings>\r\n");

    // oobeSystem pass
    s.push_str("  <settings pass=\"oobeSystem\">\r\n    <component name=\"Microsoft-Windows-Shell-Setup\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\">\r\n      <OOBE>\r\n");
    if o.skip_eula { s.push_str("        <HideEULAPage>true</HideEULAPage>\r\n"); }
    if o.bypass_nro || o.create_local { s.push_str("        <HideOnlineAccountScreens>true</HideOnlineAccountScreens>\r\n"); }
    if o.disable_telemetry { s.push_str("        <HideWirelessSetupInOOBE>true</HideWirelessSetupInOOBE><ProtectYourPC>3</ProtectYourPC>\r\n"); }
    s.push_str("      </OOBE>\r\n");
    if o.create_local {
        s.push_str(&format!("      <UserAccounts><LocalAccounts><LocalAccount wcm:action=\"add\"><Name>{}</Name><Group>Administrators</Group><Password><Value></Value><PlainText>true</PlainText></Password></LocalAccount></LocalAccounts></UserAccounts>\r\n", user));
    }
    s.push_str("    </component>\r\n  </settings>\r\n</unattend>\r\n");
    s
}
