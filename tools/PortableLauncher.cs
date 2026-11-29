using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Security.Cryptography;
using System.Windows.Forms;
using Microsoft.Win32;

internal static class PortableLauncher
{
    private static void RestoreStartupFiles(Assembly app, string directory)
    {
        string[] names = { "shvi/shvi_core.dll", "app/work/SMP-Absolute-RP/smp/adapters/gta6/open-world-1.0.2.1.zip" };
        using (Stream resource = app.GetManifestResourceStream("client.zip"))
        using (var zip = new ZipArchive(resource, ZipArchiveMode.Read))
        using (var hash = SHA256.Create()) {
            foreach (string name in names) {
                var entry = zip.GetEntry(name);
                string path = Path.Combine(directory, name);
                if (File.Exists(path) && new FileInfo(path).Length == entry.Length) {
                    using (var local = File.OpenRead(path))
                    using (var original = entry.Open()) {
                        if (BitConverter.ToString(hash.ComputeHash(local)) == BitConverter.ToString(hash.ComputeHash(original)))
                            continue;
                    }
                }
                Directory.CreateDirectory(Path.GetDirectoryName(path));
                string temp = path + "." + Guid.NewGuid().ToString("N");
                try {
                    using (var input = entry.Open())
                    using (var output = new FileStream(temp, FileMode.CreateNew, FileAccess.Write))
                        input.CopyTo(output);
                    if (File.Exists(path)) File.Replace(temp, path, null);
                    else {
                        try { File.Move(temp, path); }
                        catch (IOException) { if (!File.Exists(path)) throw; }
                    }
                } finally { File.Delete(temp); }
            }
        }
    }

    private static string InstallPayload(string data)
    {
        Assembly app = Assembly.GetExecutingAssembly();
        string root = Path.GetFullPath(Path.Combine(data, "bin"));
        Directory.CreateDirectory(root);
        string final = Path.Combine(root, app.ManifestModule.ModuleVersionId.ToString("N").Substring(0, 16));
        if (Directory.Exists(final)) {
            RestoreStartupFiles(app, final);
            return final;
        }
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
                using (Process install = Process.Start(Path.Combine(dir, "MicrosoftEdgeWebview2Setup.exe"), "/silent /install")) {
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
