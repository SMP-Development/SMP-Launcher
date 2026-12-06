using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

// SMP-Setup.exe: puts SMP.exe (the "SMP.exe" resource) into the player's own programs folder,
// makes shortcuts and registers the program for "Installed apps". No administrator rights.
// Compiled together with PortableLauncher.cs, whose Installation class is also the uninstaller
// (SMP.exe --uninstall), so an updated SMP.exe always knows how to remove itself.
//
//   SMP-Setup.exe                         the window
//   SMP-Setup.exe /S [/D=FOLDER]          silent: default choices, no window, exit code 0 or 1
internal sealed class Installer : Form
{
    private static readonly Color Night = Color.FromArgb(14, 11, 43), Dusk = Color.FromArgb(34, 18, 74),
        Neon = Color.FromArgb(255, 79, 176), Pool = Color.FromArgb(56, 232, 216), Sand = Color.FromArgb(247, 238, 220),
        Dim = Color.FromArgb(201, 191, 216);

    private readonly TextBox folder = new TextBox();
    private readonly CheckBox desktop = new CheckBox(), start = new CheckBox();
    private readonly Button browse = new Button(), install = new Button();
    private readonly ProgressBar progress = new ProgressBar();
    private readonly Label status = new Label();
    private bool busy;

    private static string T(string ru, string en) { return Installation.T(ru, en); }

    private Installer()
    {
        SuspendLayout();
        AutoScaleDimensions = new SizeF(96F, 96F);
        AutoScaleMode = AutoScaleMode.Dpi;
        ClientSize = new Size(520, 330);
        Text = T("Установка SMP Launcher", "SMP Launcher Setup");
        Icon = Icon.ExtractAssociatedIcon(Assembly.GetExecutingAssembly().Location);
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        StartPosition = FormStartPosition.CenterScreen;
        BackColor = Night;
        ForeColor = Sand;
        Font = new Font("Segoe UI", 10F);

        Version v = Assembly.GetExecutingAssembly().GetName().Version;
        var title = new Label { Text = "SMP Launcher", Font = new Font("Segoe UI Semibold", 20F), ForeColor = Neon, AutoSize = true, Location = new Point(22, 18) };
        var lede = new Label { Text = T("Мультиплеер для GTA VI. Версия ", "Multiplayer for GTA VI. Version ") + v.ToString(3), ForeColor = Dim, AutoSize = true, Location = new Point(26, 62) };
        var caption = new Label { Text = T("Папка установки", "Install folder"), AutoSize = true, Location = new Point(26, 100) };
        folder.SetBounds(28, 124, 360, 26);
        folder.BackColor = Dusk;
        folder.ForeColor = Sand;
        folder.BorderStyle = BorderStyle.FixedSingle;
        folder.Text = Installation.InstalledFolder() ?? Installation.DefaultFolder;
        folder.AccessibleName = caption.Text;
        Style(browse, T("Обзор…", "Browse…"), Night, Sand);
        browse.SetBounds(398, 122, 96, 30);
        browse.Click += delegate { Browse(); };
        desktop.Text = T("Создать ярлык на рабочем столе", "Create a desktop shortcut");
        desktop.SetBounds(28, 166, 460, 26);
        desktop.Checked = true;
        start.Text = T("Запустить SMP Launcher после установки", "Start SMP Launcher after the installation");
        start.SetBounds(28, 194, 460, 26);
        start.Checked = true;
        progress.SetBounds(28, 234, 466, 8);
        progress.Visible = false;
        status.SetBounds(26, 250, 300, 64);
        status.ForeColor = Dim;
        status.Text = T("Права администратора не нужны.", "No administrator rights are needed.");
        Style(install, T("Установить", "Install"), Neon, Night);
        install.SetBounds(344, 270, 150, 40);
        install.Click += delegate { Start(); };
        AcceptButton = install;
        Controls.AddRange(new Control[] { title, lede, caption, folder, browse, desktop, start, progress, status, install });
        ResumeLayout(false);
        PerformLayout();
        ActiveControl = install;
        FormClosing += delegate(object sender, FormClosingEventArgs e) { if (busy) e.Cancel = true; };
    }

    private static void Style(Button button, string text, Color back, Color fore)
    {
        button.Text = text;
        button.FlatStyle = FlatStyle.Flat;
        button.FlatAppearance.BorderColor = back == Night ? Pool : back;
        button.BackColor = back;
        button.ForeColor = fore;
    }

    private void Browse()
    {
        using (var dialog = new FolderBrowserDialog()) {
            dialog.Description = T("Папка для SMP Launcher", "Folder for SMP Launcher");
            if (dialog.ShowDialog(this) != DialogResult.OK) return;
            string path = dialog.SelectedPath;
            // "D:\Games" means a folder of its own inside it.
            if (!string.Equals(Path.GetFileName(path), Installation.Name, StringComparison.OrdinalIgnoreCase))
                path = Path.Combine(path, Installation.Name);
            folder.Text = path;
        }
    }

    private void Start()
    {
        string target = folder.Text.Trim();
        bool shortcut = desktop.Checked, launch = start.Checked;
        while (Installation.LauncherRunning())
            if (MessageBox.Show(this, T("Закройте SMP Launcher и игру, затем нажмите «Повтор».", "Close SMP Launcher and the game, then press Retry."),
                Text, MessageBoxButtons.RetryCancel, MessageBoxIcon.Information) != DialogResult.Retry) return;
        busy = true;
        progress.Visible = true;
        folder.Enabled = browse.Enabled = desktop.Enabled = start.Enabled = install.Enabled = false;
        status.ForeColor = Dim;
        status.Text = T("Установка…", "Installing…");
        var worker = new Thread(delegate() {
            Exception error = null;
            string exe = null;
            try { exe = Install(target, shortcut, delegate(int p) { BeginInvoke((Action)delegate { progress.Value = p; }); }); }
            catch (Exception e) { error = e; }
            BeginInvoke((Action)delegate {
                busy = false;
                if (error != null) {
                    folder.Enabled = browse.Enabled = desktop.Enabled = start.Enabled = install.Enabled = true;
                    progress.Visible = false;
                    status.ForeColor = Color.FromArgb(255, 178, 122);
                    status.Text = error.Message;
                    return;
                }
                if (launch) Process.Start(new ProcessStartInfo(exe) { UseShellExecute = false, WorkingDirectory = Path.GetDirectoryName(exe) });
                else MessageBox.Show(this, T("SMP Launcher установлен. Он есть в меню «Пуск».", "SMP Launcher is installed. Find it in the Start menu."), Text, MessageBoxButtons.OK, MessageBoxIcon.Information);
                Close();
            });
        });
        worker.SetApartmentState(ApartmentState.STA); // shell links are COM objects
        worker.IsBackground = true;
        worker.Start();
    }

    // Returns the installed SMP.exe.
    private static string Install(string target, bool shortcut, Action<int> report)
    {
        // Shell links expand variables in a path, so a folder name cannot contain one.
        target = Environment.ExpandEnvironmentVariables(target);
        if (target.Length == 0 || !Path.IsPathRooted(target)) throw new IOException(T("Укажите полный путь к папке.", "Enter the full path of a folder."));
        target = Path.GetFullPath(target).TrimEnd(Path.DirectorySeparatorChar);
        if (Path.GetPathRoot(target).TrimEnd(Path.DirectorySeparatorChar) == target) target = Path.Combine(target + Path.DirectorySeparatorChar, Installation.Name);
        string exe = Path.Combine(target, Installation.Exe), fresh = exe + ".new";
        try {
            Directory.CreateDirectory(target);
            using (Stream input = Assembly.GetExecutingAssembly().GetManifestResourceStream("SMP.exe"))
            using (var output = new FileStream(fresh, FileMode.Create, FileAccess.Write)) {
                var buffer = new byte[1 << 20];
                long done = 0;
                int n;
                while ((n = input.Read(buffer, 0, buffer.Length)) > 0) {
                    output.Write(buffer, 0, n);
                    done += n;
                    report((int)(done * 100 / input.Length));
                }
            }
            if (File.Exists(exe)) File.Delete(exe);
            File.Move(fresh, exe);
        } catch (UnauthorizedAccessException) {
            throw new IOException(T("Нет доступа к этой папке. Выберите другую.", "No access to this folder. Choose another one."));
        } finally {
            try { File.Delete(fresh); } catch (IOException) { } catch (UnauthorizedAccessException) { }
        }
        Installation.Register(target, Assembly.GetExecutingAssembly().GetName().Version.ToString(3));
        Installation.Link(Installation.StartMenuLink, exe);
        if (shortcut) Installation.Link(Installation.DesktopLink, exe);
        return exe;
    }

    [DllImport("user32.dll")]
    private static extern bool SetProcessDPIAware();

    [STAThread]
    private static int Main(string[] args)
    {
        bool silent = false;
        string target = null;
        foreach (string arg in args) {
            if (string.Equals(arg, "/S", StringComparison.OrdinalIgnoreCase)) silent = true;
            else if (arg.StartsWith("/D=", StringComparison.OrdinalIgnoreCase)) target = arg.Substring(3);
        }
        if (silent) {
            try {
                if (Installation.LauncherRunning()) throw new IOException("SMP Launcher is running.");
                Install(target ?? Installation.InstalledFolder() ?? Installation.DefaultFolder, true, delegate { });
                return 0;
            } catch (Exception e) {
                Console.Error.WriteLine(e.Message);
                return 1;
            }
        }
        SetProcessDPIAware();
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        Application.Run(new Installer());
        return 0;
    }
}
