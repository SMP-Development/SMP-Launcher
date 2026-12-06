using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.RegularExpressions;
using System.Windows.Forms;
using Microsoft.Win32;

// SMP.exe: the launcher plus one bundled SMP version (the "client.zip" resource).
// The bundle is unpacked into %LOCALAPPDATA%\SMP\versions\<version>\ next to the versions the
// launcher downloads, and the launcher runs from its own copy in %LOCALAPPDATA%\SMP\launcher\,
// so a replaced version can be deleted while the window is open.
// The launcher updates this file itself (src/updates.rs): it gets the path in SMP_PLAYER_EXE, renames
// the running file to SMP.exe.old, puts the verified new one in its place and, for a restart, exits
// with code 75. "SMP.exe --uninstall [--quiet]" removes an installed copy (tools/Installer.cs).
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
        if (!m.Success) throw new InvalidDataException(Installation.T("В комплекте SMP повреждён ", "The SMP bundle is damaged: ") + Manifest + ".");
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
                throw new InvalidDataException(Installation.T("Некорректный путь в комплекте SMP.", "Invalid path in the SMP bundle."));
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            using (Stream input = entry.Open())
            using (Stream output = new FileStream(path, FileMode.CreateNew, FileAccess.Write))
                input.CopyTo(output);
        }
    }

    // Unpacks the bundled version unless this very build is already there. Returns its folder.
    private static string InstallBundle(Assembly app, string versions, bool force, out string version, out string releasesUrl, out string endpoint)
    {
        string id = BundleId(app);
        using (Stream resource = app.GetManifestResourceStream("client.zip"))
        using (var zip = new ZipArchive(resource, ZipArchiveMode.Read)) {
            string manifest = ReadEntry(zip, Manifest);
            version = manifest == null ? LegacyVersion : VersionOf(manifest);
            releasesUrl = (ReadEntry(zip, "releases-url.txt") ?? "").Trim();
            endpoint = (ReadEntry(zip, "server-address.txt") ?? "").Trim();
            Directory.CreateDirectory(versions);
            string final = Path.Combine(versions, version);
            string omit = Path.Combine(versions, ".omit-bundle-" + id);
            string pending = Path.Combine(versions, ".remove-" + version);
            if (!force && File.Exists(omit)) return null;
            string marker = Path.Combine(final, ".bundle-id");
            if (!File.Exists(pending) && File.Exists(marker) && File.ReadAllText(marker).Trim() == id) {
                RestoreStartupFiles(app, final);
                File.Delete(omit);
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
                    catch (IOException) { if (File.Exists(pending) || File.Exists(omit)) throw; return final; }
                    catch (UnauthorizedAccessException) { if (File.Exists(pending) || File.Exists(omit)) throw; return final; }
                    previous = hold;
                }
                try { Directory.Move(staging, final); }
                catch {
                    if (previous != null && !Directory.Exists(final)) Directory.Move(previous, final);
                    throw;
                }
                File.Delete(pending);
                File.Delete(omit);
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
    private static string InstallLauncher(Assembly app, string data)
    {
        string dir = Path.Combine(data, "launcher", BundleId(app));
        string exe = Path.Combine(dir, "smp-launcher.exe");
        if (!File.Exists(exe)) {
            string staging = dir + ".staging";
            if (Directory.Exists(staging)) Directory.Delete(staging, true);
            Directory.CreateDirectory(staging);
            using (Stream resource = app.GetManifestResourceStream("client.zip"))
            using (var zip = new ZipArchive(resource, ZipArchiveMode.Read)) {
                foreach (string name in new [] { "smp-launcher.exe", "WebView2Loader.dll" }) {
                    var entry = zip.GetEntry(name);
                    if (entry == null) continue;
                    using (Stream input = entry.Open())
                    using (Stream output = File.Create(Path.Combine(staging, name))) input.CopyTo(output);
                }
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

    private const int RestartCode = 75;

    // Files an update leaves beside SMP.exe: the previous copy, or an interrupted download.
    private static void CleanUpdates(string player)
    {
        string name = Path.GetFileName(player);
        foreach (string pattern in new [] { name + ".old*", name + ".new" })
            foreach (string file in Directory.GetFiles(Path.GetDirectoryName(player), pattern)) {
                try { File.Delete(file); } catch (IOException) { } catch (UnauthorizedAccessException) { }
            }
    }

    private static string Quote(string s) { return "\"" + s + "\""; }

    [STAThread]
    private static int Main(string[] args)
    {
        bool extractOnly = args.Length == 1 && args[0] == "--extract-only";
        if (args.Length > 0 && args[0] == "--uninstall")
            return Installation.Uninstall(args.Length > 1 && args[1] == "--quiet");
        FileStream session = null;
        try {
            Assembly app = Assembly.GetExecutingAssembly();
            string player = app.Location;
            string data = Path.Combine(Environment.GetEnvironmentVariable("LOCALAPPDATA"), "SMP");
            string versions = Path.Combine(data, "versions");
            Directory.CreateDirectory(versions);
            try { session = new FileStream(versions + ".launcher-lock", FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None); }
            catch (IOException e) { throw new IOException(Installation.T("Не удалось открыть хранилище версий. Закройте другие окна SMP и повторите.", "Could not open the SMP versions folder. Close other SMP windows and try again."), e); }
            try { CleanUpdates(player); } catch (IOException) { } catch (UnauthorizedAccessException) { }
            Installation.Refresh(player, app.GetName().Version);
            string version, releasesUrl, endpoint;
            string bundle = InstallBundle(app, versions, extractOnly, out version, out releasesUrl, out endpoint);
            string launcher = InstallLauncher(app, data);
            if (extractOnly) return 0;
            if (!HasWebView()) {
                string setup = Path.Combine(bundle ?? Path.GetDirectoryName(launcher), "MicrosoftEdgeWebview2Setup.exe");
                if (bundle == null) {
                    using (Stream resource = app.GetManifestResourceStream("client.zip"))
                    using (var zip = new ZipArchive(resource, ZipArchiveMode.Read))
                    using (Stream input = zip.GetEntry("MicrosoftEdgeWebview2Setup.exe").Open())
                    using (Stream output = File.Create(setup)) input.CopyTo(output);
                }
                using (Process install = Process.Start(setup, "/silent /install")) {
                    install.WaitForExit();
                    if (!HasWebView()) throw new IOException(Installation.T("Не удалось установить WebView2. Код ", "Could not install WebView2. Code ") + install.ExitCode);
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
            if (bundle != null && File.Exists(Path.Combine(bundle, "server-address.txt")))
                endpoint = File.ReadAllText(Path.Combine(bundle, "server-address.txt")).Trim();
            if (endpoint.Length > 0) start.EnvironmentVariables["SMP_PUBLIC_ENDPOINT"] = endpoint;
            start.EnvironmentVariables["SMP_PLAYER_EXE"] = player;
            start.EnvironmentVariables["SMP_BUNDLE_ID"] = BundleId(app);
            start.EnvironmentVariables["SMP_BUNDLE_VERSION"] = version;
            start.EnvironmentVariables["SMP_BUNDLE_ROOT"] = versions;
            using (Process window = Process.Start(start)) {
                window.WaitForExit();
                if (window.ExitCode != RestartCode) return window.ExitCode;
            }
            // The path now holds the updated file. It needs the lock of this process.
            session.Dispose();
            session = null;
            using (Process.Start(new ProcessStartInfo(player) { UseShellExecute = false, WorkingDirectory = Path.GetDirectoryName(player) })) {
                return 0;
            }
        } catch (Exception error) {
            if (extractOnly) {
                Console.Error.WriteLine(error.Message);
                return 1;
            }
            MessageBox.Show(error.Message, "SMP Launcher", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        } finally { if (session != null) session.Dispose(); }
    }
}

// Where the installer puts SMP.exe, how Windows knows it, and how it is removed. Shared with
// tools/Installer.cs, which is compiled together with this file. Everything is per user.
internal static class Installation
{
    public const string Name = "SMP Launcher";
    public const string Exe = "SMP.exe";
    private const string Key = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\SMP Launcher";

    public static string T(string ru, string en)
    {
        return CultureInfo.CurrentUICulture.TwoLetterISOLanguageName == "ru" ? ru : en;
    }

    private static string Local { get { return Environment.GetEnvironmentVariable("LOCALAPPDATA"); } }
    public static string DefaultFolder { get { return Path.Combine(Local, "Programs", Name); } }
    public static string StartMenuLink { get { return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), Name + ".lnk"); } }
    public static string DesktopLink { get { return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), Name + ".lnk"); } }

    public static string InstalledFolder()
    {
        using (RegistryKey key = Registry.CurrentUser.OpenSubKey(Key)) {
            string folder = key == null ? null : key.GetValue("InstallLocation") as string;
            return string.IsNullOrEmpty(folder) || !Path.IsPathRooted(folder) ? null : folder;
        }
    }

    private static bool SamePath(string a, string b)
    {
        return a != null && b != null && string.Equals(Path.GetFullPath(a).TrimEnd('\\'), Path.GetFullPath(b).TrimEnd('\\'), StringComparison.OrdinalIgnoreCase);
    }

    public static void Register(string folder, string version)
    {
        string exe = Path.Combine(folder, Exe);
        using (RegistryKey key = Registry.CurrentUser.CreateSubKey(Key)) {
            key.SetValue("DisplayName", Name);
            key.SetValue("DisplayIcon", exe);
            key.SetValue("DisplayVersion", version);
            key.SetValue("Publisher", "SMP");
            key.SetValue("URLInfoAbout", "https://6mp.pro");
            key.SetValue("InstallLocation", folder);
            key.SetValue("UninstallString", "\"" + exe + "\" --uninstall");
            key.SetValue("QuietUninstallString", "\"" + exe + "\" --uninstall --quiet");
            key.SetValue("EstimatedSize", (int)(new FileInfo(exe).Length / 1024), RegistryValueKind.DWord);
            key.SetValue("NoModify", 1, RegistryValueKind.DWord);
            key.SetValue("NoRepair", 1, RegistryValueKind.DWord);
        }
    }

    // After an update Windows still lists the old version. Builds without a version say nothing.
    public static void Refresh(string player, Version version)
    {
        try {
            if (version == null || version.ToString(3) == "0.0.0" || !SamePath(InstalledFolder(), Path.GetDirectoryName(player))) return;
            using (RegistryKey key = Registry.CurrentUser.OpenSubKey(Key, true))
                if (key != null) key.SetValue("DisplayVersion", version.ToString(3));
        } catch (Exception) { } // only the text in "Installed apps"
    }

    // The launcher (or its wrapper) holds this file for its whole run.
    public static bool LauncherRunning()
    {
        string path = Path.Combine(Local, "SMP", "versions.launcher-lock");
        if (!File.Exists(path)) return false;
        try { using (new FileStream(path, FileMode.Open, FileAccess.ReadWrite, FileShare.None)) return false; }
        catch (IOException) { return true; }
        catch (UnauthorizedAccessException) { return false; }
    }

    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    private class ShellLink { }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("000214F9-0000-0000-C000-000000000046")]
    private interface IShellLinkW
    {
        void GetPath(IntPtr file, int size, IntPtr data, uint flags);
        void GetIDList(out IntPtr list);
        void SetIDList(IntPtr list);
        void GetDescription(IntPtr text, int size);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string text);
        void GetWorkingDirectory(IntPtr dir, int size);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string dir);
        void GetArguments(IntPtr args, int size);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string args);
        void GetHotkey(out short key);
        void SetHotkey(short key);
        void GetShowCmd(out int cmd);
        void SetShowCmd(int cmd);
        void GetIconLocation(IntPtr path, int size, out int icon);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string path, int icon);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string path, uint reserved);
        void Resolve(IntPtr window, uint flags);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string file);
    }

    public static void Link(string link, string exe)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(link));
        var shell = (IShellLinkW)new ShellLink();
        shell.SetPath(exe);
        shell.SetWorkingDirectory(Path.GetDirectoryName(exe));
        shell.SetDescription(T("Мультиплеер для GTA VI", "Multiplayer for GTA VI"));
        shell.SetIconLocation(exe, 0);
        ((System.Runtime.InteropServices.ComTypes.IPersistFile)shell).Save(link, true);
    }

    private static void Remove(string path, List<string> left)
    {
        try {
            if (Directory.Exists(path)) Directory.Delete(path, true);
            else File.Delete(path);
        }
        catch (DirectoryNotFoundException) { }
        catch (IOException) { left.Add(path); }
        catch (UnauthorizedAccessException) { left.Add(path); }
    }

    // Quiet removal and the default choice keep everything personal: game saves, favorites, settings
    // and the keys of local characters.
    public static int Uninstall(bool quiet)
    {
        string player = Assembly.GetExecutingAssembly().Location, folder = Path.GetDirectoryName(player);
        if (!SamePath(InstalledFolder(), folder)) {
            if (!quiet) MessageBox.Show(T("Эта копия SMP.exe не установлена: её можно просто удалить.", "This copy of SMP.exe is not installed: you can simply delete it."), Name);
            return 1;
        }
        bool personal = false;
        if (!quiet) {
            DialogResult answer = MessageBox.Show(
                T("Удалить SMP Launcher и установленные версии SMP?\n\nСохранения игры, избранные серверы и настройки останутся на компьютере.",
                  "Remove SMP Launcher and the installed SMP versions?\n\nGame saves, favorite servers and settings stay on this computer."),
                Name, MessageBoxButtons.YesNo, MessageBoxIcon.Question, MessageBoxDefaultButton.Button2);
            if (answer != DialogResult.Yes) return 1;
            personal = MessageBox.Show(
                T("Удалить также сохранения SMP, избранное, настройки и ключи персонажей? Вернуть их будет нельзя.",
                  "Also delete SMP saves, favorites, settings and character keys? They cannot be restored."),
                Name, MessageBoxButtons.YesNo, MessageBoxIcon.Warning, MessageBoxDefaultButton.Button2) == DialogResult.Yes;
        }
        while (LauncherRunning()) {
            if (quiet || MessageBox.Show(T("Закройте SMP Launcher и игру, затем нажмите «Повтор».", "Close SMP Launcher and the game, then press Retry."),
                Name, MessageBoxButtons.RetryCancel, MessageBoxIcon.Information) != DialogResult.Retry) return 1;
        }
        var left = new List<string>();
        string data = Path.Combine(Local, "SMP");
        if (personal) Remove(data, left);
        else foreach (string name in new [] { "versions", "launcher", "cache", "versions.launcher-lock", "launcher.log" }) Remove(Path.Combine(data, name), left);
        Remove(Path.Combine(Local, "dev.smp.launcher"), left); // WebView2 data of the launcher window
        Remove(StartMenuLink, left);
        Remove(DesktopLink, left);
        Registry.CurrentUser.DeleteSubKeyTree(Key, false);
        if (!quiet) MessageBox.Show(left.Count == 0 ? T("SMP Launcher удалён.", "SMP Launcher is removed.")
            : T("SMP Launcher удалён. Эти файлы заняты, удалите их вручную:\n", "SMP Launcher is removed. These files are in use, delete them yourself:\n") + string.Join("\n", left.ToArray()), Name);
        // This file is still running: cmd deletes it, and then the folder if nothing else is in it.
        var finish = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, "cmd.exe"),
            "/d /c ping -n 4 127.0.0.1 >nul & del /f /q \"%SMP_REMOVE%\" \"%SMP_REMOVE%.old*\" \"%SMP_REMOVE%.new\" & rmdir \"%SMP_REMOVE_DIR%\"");
        finish.EnvironmentVariables["SMP_REMOVE"] = player;
        finish.EnvironmentVariables["SMP_REMOVE_DIR"] = folder;
        finish.UseShellExecute = false;
        finish.CreateNoWindow = true;
        finish.WorkingDirectory = Environment.SystemDirectory;
        Process.Start(finish).Dispose();
        return 0;
    }
}
