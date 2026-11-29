using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Windows.Forms;
using Microsoft.Win32;

internal static class PortableLauncher
{
    private static string InstallPayload(string data)
    {
        Assembly app = Assembly.GetExecutingAssembly();
        string root = Path.GetFullPath(Path.Combine(data, "bin"));
        Directory.CreateDirectory(root);
        string final = Path.Combine(root, app.ManifestModule.ModuleVersionId.ToString("N").Substring(0, 16));
        if (Directory.Exists(final)) return final;
        string staging = Path.Combine(root, Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(staging);
        try {
            using (Stream resource = app.GetManifestResourceStream("client.zip"))
            using (var zip = new ZipArchive(resource, ZipArchiveMode.Read)) {
                foreach (ZipArchiveEntry entry in zip.Entries) {
                    string path = Path.GetFullPath(Path.Combine(staging, entry.FullName));
                    if (!path.StartsWith(staging + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase))
                        throw new InvalidDataException("Некорректный путь в комплекте SMP.");
                    Directory.CreateDirectory(Path.GetDirectoryName(path));
                    using (Stream input = entry.Open())
                    using (Stream output = new FileStream(path, FileMode.CreateNew, FileAccess.Write))
                        input.CopyTo(output);
                }
            }
            try { Directory.Move(staging, final); }
            catch (IOException) { if (!Directory.Exists(final)) throw; }
        } finally {
            if (Directory.Exists(staging)) Directory.Delete(staging, true);
        }
        return final;
    }

    private static bool HasWebView()
    {
        const string key = @"\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
        foreach (string root in new [] { @"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node", @"HKEY_CURRENT_USER\Software" }) {
            Version version;
            if (Version.TryParse(Registry.GetValue(root + key, "pv", "") as string, out version)
                && version > new Version(0, 0, 0, 0)) return true;
        }
        return false;
    }

    [STAThread]
    private static int Main(string[] args)
    {
        try {
            string data = Path.Combine(Environment.GetEnvironmentVariable("LOCALAPPDATA"), "SMP");
            string dir = InstallPayload(data);
            if (args.Length == 1 && args[0] == "--extract-only") return 0;
            if (!HasWebView()) {
                if (MessageBox.Show("Для интерфейса SMP нужен Microsoft Edge WebView2. Установить его с серверов Microsoft?",
                                    "SMP Launcher", MessageBoxButtons.YesNo, MessageBoxIcon.Question)
                        != DialogResult.Yes) return 0;
                using (Process install = Process.Start(Path.Combine(dir, "MicrosoftEdgeWebview2Setup.exe"), "/install")) {
                    install.WaitForExit();
                    if (!HasWebView()) throw new IOException("Не удалось установить WebView2. Код " + install.ExitCode);
                }
            }
            string command = "--database \"" + Path.Combine(data, "servers.sqlite3") + "\" --host \""
                + Path.Combine(dir, @"python\SMP-Host.exe") + "\" catalog";
            var start = new ProcessStartInfo(Path.Combine(dir, "smp-launcher.exe"), command);
            start.UseShellExecute = false;
            start.WorkingDirectory = dir;
            start.EnvironmentVariables["SMP_PUBLIC_ENDPOINT"] = File.ReadAllText(Path.Combine(dir, "server-address.txt")).Trim();
            if (String.IsNullOrWhiteSpace(start.EnvironmentVariables["SMP_NICKNAME"]))
                start.EnvironmentVariables["SMP_NICKNAME"] = "Player_" + Guid.NewGuid().ToString("N").Substring(0, 10);
            using (Process window = Process.Start(start)) {
                window.WaitForExit();
                return window.ExitCode;
            }
        } catch (Exception error) {
            if (args.Length == 1 && args[0] == "--extract-only") {
                Console.Error.WriteLine(error.Message);
                return 1;
            }
            MessageBox.Show(error.Message, "SMP Launcher", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }
}
