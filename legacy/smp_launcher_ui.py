"""SMP server browser for the prepared Windows client."""
from concurrent.futures import ThreadPoolExecutor
import ipaddress
import os
from pathlib import Path
import sqlite3
import tkinter as tk
from tkinter import filedialog, messagebox, simpledialog, ttk

from addresses import endpoint

HERE = Path(__file__).resolve().parent

class Browser:
    def __init__(self, window, database, backend):
        self.backend = backend
        self.window = window
        self.db = sqlite3.connect(database)
        self.db.executescript("""
            CREATE TABLE IF NOT EXISTS favorites (address TEXT PRIMARY KEY, name TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        """)
        self.executor = ThreadPoolExecutor(max_workers=1)
        self.catalog = None
        self.loading = None
        self.game = None
        self.trees = []
        window.title("SMP — серверы")
        window.geometry("780x470")
        window.minsize(560, 360)
        style = ttk.Style(window)
        if "vista" in style.theme_names():
            style.theme_use("vista")
        style.configure("Treeview", rowheight=30)
        outer = ttk.Frame(window,padding=16)
        outer.pack(fill="both",expand=True)
        top = ttk.Frame(outer)
        top.pack(fill="x",pady=(0,12))
        ttk.Label(top,text="Серверы SMP",font=("Inter",17,"bold")).pack(side="left")
        self.nick = tk.StringVar(value=self.setting("nickname",os.environ.get("SMP_NICKNAME","")))
        ttk.Entry(top,textvariable=self.nick,width=22).pack(side="right")
        ttk.Label(top,text="Ник").pack(side="right",padx=8)
        self.tabs = ttk.Notebook(outer)
        self.tabs.pack(fill="both",expand=True)
        for title in ("Hosted","Избранное"):
            tab = ttk.Frame(self.tabs,padding=6)
            self.tabs.add(tab,text=title)
            tree = ttk.Treeview(tab,columns=("name","address","state"),show="headings",selectmode="browse")
            for key,label,width in (("name","Сервер",230),("address","IP и порт",165),("state","Доступ",110)):
                tree.heading(key,text=label,anchor="w")
                tree.column(key,width=width,minwidth=80)
            scroll=ttk.Scrollbar(tab,orient="vertical",command=tree.yview)
            tree.configure(yscrollcommand=scroll.set)
            scroll.pack(side="right",fill="y")
            tree.pack(fill="both",expand=True)
            tree.bind("<Double-1>",lambda event:self.connect())
            tree.bind("<Return>",lambda event:self.connect())
            self.trees.append(tree)
        bar = ttk.Frame(outer)
        bar.pack(fill="x",pady=(10,0))
        ttk.Button(bar,text="Добавить по IP…",command=self.add_ip).pack(side="left")
        self.favorite_button=ttk.Button(bar,text="В избранное",command=self.favorite)
        self.favorite_button.pack(side="left",padx=5)
        ttk.Button(bar,text="Обновить",command=self.refresh).pack(side="left")
        self.play=ttk.Button(bar,text="Подключиться",command=self.connect)
        self.play.pack(side="right")
        self.status=tk.StringVar()
        ttk.Label(outer,textvariable=self.status,wraplength=700).pack(fill="x",pady=(8,0))
        self.tabs.bind("<<NotebookTabChanged>>", lambda _: self.tab_changed())
        menu=tk.Menu(window)
        help_menu=tk.Menu(menu,tearoff=False)
        help_menu.add_command(label="Права на программный код",command=lambda:messagebox.showinfo("Права на код",(HERE/"NOTICE-RU.md").read_text("utf-8"),parent=window))
        menu.add_cascade(label="Справка",menu=help_menu)
        window.configure(menu=menu)
        window.protocol("WM_DELETE_WINDOW",self.close)
        self.render()
        self.refresh()

    def setting(self,key,default=""):
        row=self.db.execute("SELECT value FROM settings WHERE key=?",(key,)).fetchone()
        return row[0] if row else default

    def save(self,key,value):
        with self.db:
            self.db.execute("INSERT OR REPLACE INTO settings VALUES (?,?)",(key,value))

    def refresh(self):
        if self.loading is not None:
            return
        self.status.set("Загрузка каталога…")
        self.loading=self.executor.submit(self.backend.listings)
        self.window.after(80,self.finish_refresh)

    def finish_refresh(self):
        if not self.loading.done():
            self.window.after(80,self.finish_refresh)
            return
        try:
            self.catalog=self.loading.result()
            self.status.set("Платных размещений пока нет." if not self.catalog["hosted"] else "")
        except (OSError,ValueError) as error:
            self.catalog=None
            self.status.set(str(error))
        self.loading=None
        self.render()

    def render(self):
        catalog=self.catalog or {"hosted":[],"bans":[]}
        names={r["address"]:r["name"] for r in catalog["hosted"]}
        blocked={r["address"] for r in catalog["bans"]}
        favorites=self.db.execute("SELECT address,name FROM favorites ORDER BY name COLLATE NOCASE").fetchall()
        for tree,rows in zip(self.trees,(names.items(),favorites)):
            selected=tree.selection()
            for row in tree.get_children():
                tree.delete(row)
            for address,name in rows:
                state="Бан SMP" if address in blocked else ("Разрешён" if self.catalog is not None else "Нет каталога")
                tree.insert("", "end",iid=address,values=(names.get(address,name),address,state))
            if selected and tree.exists(selected[0]):
                tree.selection_set(selected[0])

    def tab_changed(self):
        self.favorite_button.configure(text="Убрать" if self.tabs.index("current")==1 else "В избранное")

    def selected(self):
        tree=self.trees[self.tabs.index("current")]
        rows=tree.selection()
        if not rows:
            self.status.set("Выберите сервер в списке.")
            return None
        return rows[0],tree.item(rows[0],"values")[0]

    def add(self,address,name):
        with self.db:
            self.db.execute("INSERT OR IGNORE INTO favorites VALUES (?,?)",(address,name))
        self.tabs.select(1)
        self.render()
        self.trees[1].selection_set(address)
        self.trees[1].see(address)
        self.status.set("Сервер сохранён в избранном.")

    def add_ip(self):
        value=simpledialog.askstring("Добавить в избранное","IP сервера или IP:порт",parent=self.window)
        if value is None:
            return
        try:
            address,_,_=endpoint(value)
            self.add(address,address)
        except ValueError as error:
            self.status.set(str(error))

    def favorite(self):
        row=self.selected()
        if not row:
            return
        if self.tabs.index("current")==0:
            self.add(*row)
        else:
            with self.db:
                self.db.execute("DELETE FROM favorites WHERE address=?",(row[0],))
            self.render()
            self.status.set("Сервер удалён из избранного.")

    def connect(self):
        row=self.selected()
        if not row or self.game:
            return
        address,host,port=endpoint(row[0])
        nickname=self.nick.get().strip()
        if not 3<=len(nickname)<=24 or not all(c.isalnum() or c in " _" for c in nickname):
            self.status.set("Введите ник из 3–24 букв, цифр, пробелов или знаков подчёркивания.")
            return
        if not self.catalog or any(b["address"]==address for b in self.catalog["bans"]):
            self.status.set("Сервер заблокирован или каталог недоступен.")
            return
        env=dict(os.environ,SMP_SERVER_HOST=host,SMP_SERVER_PORT=str(port))
        if not ipaddress.ip_address(host).is_loopback and not env.get("SMP_CREDENTIALS"):
            creds=self.setting("tls/"+address)
            if not creds or not all((Path(creds)/f).is_file() for f in ("ca.pem","cert.pem","key.pem")):
                creds=filedialog.askdirectory(title="Папка приглашения SMP (ca.pem, cert.pem, key.pem)",parent=self.window)
                if not creds:
                    return
                self.save("tls/"+address,creds)
            env["SMP_CREDENTIALS"]=creds
        self.save("nickname",nickname)
        try:
            self.game=self.backend.launch(host,port,nickname,env.get("SMP_CREDENTIALS"))
        except (OSError,ValueError) as error:
            self.status.set(str(error))
            return
        self.play.state(["disabled"])
        self.status.set(f"Подключение к {address}…")
        self.window.after(500,self.poll_game)

    def poll_game(self):
        code=self.game.poll()
        if code is None:
            self.window.after(500,self.poll_game)
            return
        self.game=None
        self.play.state(["!disabled"])
        self.status.set("Сеанс завершён." if code==0 else f"Ошибка запуска ({code}). Журнал: {Path(os.environ.get('LOCALAPPDATA') or Path.home()/'.local/share')/'SMP'/'launcher.log'}")
        if not code:
            self.refresh()

    def close(self):
        self.save("nickname",self.nick.get().strip())
        self.executor.shutdown(wait=False,cancel_futures=True)
        self.db.close()
        self.window.destroy()
