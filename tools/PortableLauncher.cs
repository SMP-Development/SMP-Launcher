using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.RegularExpressions;
using System.Windows.Forms;
using Microsoft.Win32;

// SMP.exe: the launcher plus one bundled SMP version (the "client.zip" resource).
// The bundle is unpacked into %LOCALAPPDATA%\SMP\versions\<version>\ next to the versions the
// launcher downloads, and the launcher runs from its own copy in %LOCALAPPDATA%\SMP\launcher\,
// so a replaced version can be deleted while the window is open.
internal static class PortableLauncher
{
    private const string Manifest = "smp-version.json";
    // Bundles built before versioning have no manifest: they are SMP 0.3.0.
    private const string LegacyVersion = "0.3.0";
    private const string LegacyManifest = "{\"version\":\"0.3.0\",\"service\":[\"python/SMP-Host.exe\",\"catalog\"]}";

    private static string BundleId(Assembly app)
    {
        return app.ManifestModule.ModuleVersionId.ToString("N").Substring(0, 16);
    }

    private static string ReadEntry(ZipArchive zip, string name)
    {
        var entry = zip.GetEntry(name);
        if (entry == null) return null;
        using (var reader = new StreamReader(entry.Open())) return reader.ReadToEnd();
    }

    private static string VersionOf(string manifest)
    {
        var m = Regex.Match(manifest ?? "", "\"version\"\\s*:\\s*\"(\\d{1,6}\\.\\d{1,6}\\.\\d{1,6})\"");
        if (!m.Success) throw new InvalidDataException("В комплекте SMP повреждён " + Manifest + ".");
        return m.Groups[1].Value;
    }

    private static void RestoreStartupFiles(Assembly app, string directory)
    {
        string[] names = { "shvi/shvi_core.dll", "app/work/SMP-Absolute-RP/smp/adapters/gta6/open-world-1.0.2.1.zip" };
        using (Stream resource = app.GetManifestResourceStream("client.zip"))
        using (var zip = new ZipArchive(resource, ZipArchiveMode.Read))
        using (var hash = SHA256.Create()) {
            foreach (string name in names) {
                var entry = zip.GetEntry(name);
                if (entry == null) continue;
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

    private static void Extract(ZipArchive zip, string staging)
    {
        staging = Path.GetFullPath(staging);
        Directory.CreateDirectory(staging);
        foreach (var entry in zip.Entries) {
            if (entry.FullName.EndsWith("/")) continue;
            string path = Path.GetFullPath(Path.Combine(staging, entry.FullName));
            if (!path.StartsWith(staging + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Некорректный путь в комплекте SMP.");
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            using (Stream input = entry.Open())
            using (Stream output = new FileStream(path, FileMode.CreateNew, FileAccess.Write))
                input.CopyTo(output);
        }
    }

    // Unpacks the bundled version unless this very build is already there. Returns its folder.
    private static string InstallBundle(Assembly app, string versions, out string releasesUrl)
    {
        string id = BundleId(app);
        using (Stream resource = app.GetManifestResourceStream("client.zip"))
        using (var zip = new ZipArchive(resource, ZipArchiveMode.Read)) {
            string manifest = ReadEntry(zip, Manifest);
            string version = manifest == null ? LegacyVersion : VersionOf(manifest);
            releasesUrl = (ReadEntry(zip, "releases-url.txt") ?? "").Trim();
            Directory.CreateDirectory(versions);
            string final = Path.Combine(versions, version);
            string marker = Path.Combine(final, ".bundle-id");
            if (File.Exists(marker) && File.ReadAllText(marker).Trim() == id) {
                RestoreStartupFiles(app, final);
                return final;
            }
            string staging = Path.Combine(versions, ".staging-" + Guid.NewGuid().ToString("N"));
            string previous = null;
            try {
                Extract(zip, staging);
                if (manifest == null) File.WriteAllText(Path.Combine(staging, Manifest), LegacyManifest);
                File.WriteAllText(Path.Combine(staging, ".bundle-id"), id);
                if (Directory.Exists(final)) {
                    string hold = staging + ".previous";
                    // A busy version must remain intact if Windows refuses to move it.
                    try { Directory.Move(final, hold); }
                    catch (IOException) { return final; }
                    catch (UnauthorizedAccessException) { return final; }
                    previous = hold;
                }
                try { Directory.Move(staging, final); }
                catch {
                    if (previous != null && !Directory.Exists(final)) Directory.Move(previous, final);
                    throw;
                }
                if (previous != null) {
                    try { Directory.Delete(previous, true); }
                    catch (IOException) { }
                    catch (UnauthorizedAccessException) { }
                }
            } finally {
                if (Directory.Exists(staging)) Directory.Delete(staging, true);
            }
            return final;
        }
    }

    // The launcher runs from its own folder, not from a version that may be deleted.
    private static string InstallLauncher(Assembly app, string bundle, string data)
    {
        string dir = Path.Combine(data, "launcher", BundleId(app));
        string exe = Path.Combine(dir, "smp-launcher.exe");
        if (!File.Exists(exe)) {
            string staging = dir + ".staging";
            if (Directory.Exists(staging)) Directory.Delete(staging, true);
            Directory.CreateDirectory(staging);
            foreach (string name in new [] { "smp-launcher.exe", "WebView2Loader.dll" }) {
                string from = Path.Combine(bundle, name);
                if (File.Exists(from)) File.Copy(from, Path.Combine(staging, name));
            }
            try { Directory.Move(staging, dir); }
            catch (IOException) { if (!File.Exists(exe)) throw; }
        }
        // Older launcher copies are left by earlier builds; remove those not in use.
        foreach (string old in Directory.GetDirectories(Path.Combine(data, "launcher"))) {
            if (string.Equals(old, dir, StringComparison.OrdinalIgnoreCase)) continue;
            try { Directory.Delete(old, true); } catch (IOException) { } catch (UnauthorizedAccessException) { }
        }
        return exe;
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

    private static string Quote(string s) { return "\"" + s + "\""; }

    [STAThread]
    private static int Main(string[] args)
    {
        bool extractOnly = args.Length == 1 && args[0] == "--extract-only";
        try {
            Assembly app = Assembly.GetExecutingAssembly();
            string data = Path.Combine(Environment.GetEnvironmentVariable("LOCALAPPDATA"), "SMP");
            string releasesUrl;
            string bundle = InstallBundle(app, Path.Combine(data, "versions"), out releasesUrl);
            string launcher = InstallLauncher(app, bundle, data);
            if (extractOnly) return 0;
            if (!HasWebView()) {
                using (Process install = Process.Start(Path.Combine(bundle, "MicrosoftEdgeWebview2Setup.exe"), "/silent /install")) {
                    install.WaitForExit();
                    if (!HasWebView()) throw new IOException("Не удалось установить WebView2. Код " + install.ExitCode);
                }
            }
            string command = "--database " + Quote(Path.Combine(data, "servers.sqlite3"))
                + " --versions " + Quote(Path.Combine(data, "versions"));
            if (releasesUrl.Length > 0) command += " --releases " + Quote(releasesUrl);
            var start = new ProcessStartInfo(launcher, command);
            start.UseShellExecute = false;
            start.WorkingDirectory = Path.GetDirectoryName(launcher);
            if (String.IsNullOrWhiteSpace(start.EnvironmentVariables["SMP_NICKNAME"]))
                start.EnvironmentVariables["SMP_NICKNAME"] = "Player_" + Guid.NewGuid().ToString("N").Substring(0, 10);
            // The catalog check runs before any version is chosen, so it uses the bundled endpoint.
            string endpoint = Path.Combine(bundle, "server-address.txt");
            if (File.Exists(endpoint)) start.EnvironmentVariables["SMP_PUBLIC_ENDPOINT"] = File.ReadAllText(endpoint).Trim();
            using (Process window = Process.Start(start)) {
                window.WaitForExit();
                return window.ExitCode;
            }
        } catch (Exception error) {
            if (extractOnly) {
                Console.Error.WriteLine(error.Message);
                return 1;
            }
            MessageBox.Show(error.Message, "SMP Launcher", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }
}
