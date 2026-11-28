"""Presentation only. Passwords are returned to the local host, never logged."""
import getpass
import sys


def credentials(name, enroll):
    title = ("Регистрация" if enroll else "Вход") + " · " + name
    try:
        import tkinter as tk
        from tkinter import messagebox, ttk
        root = tk.Tk()
    except (ImportError, RuntimeError, OSError):
        root = None
    except Exception as error:
        if type(error).__name__ != "TclError":
            raise
        root = None
    if root is None:
        if not sys.stdin.isatty():
            raise ValueError("Для формы входа требуется Python с Tk или запуск из терминала")
        pw = getpass.getpass(title + " — пароль: ")
        if enroll:
            if len(pw) < 8 or pw != getpass.getpass("Повторите пароль: "):
                raise ValueError("Введите одинаковый пароль длиной от 8 символов")
            gender = input("Пол персонажа (1 — мужской, 2 — женский): ").strip()
            if gender not in ("1","2"):
                raise ValueError("Выберите пол персонажа")
            return pw, int(gender)
        return pw, 0
    root.title(title)
    root.resizable(False, False)
    form = ttk.Frame(root, padding=18)
    form.pack()
    def entry(label):
        ttk.Label(form,text=label).pack(anchor="w")
        field=ttk.Entry(form,show="•",width=30)
        field.pack(pady=(2,8))
        return field
    password=entry("Пароль")
    confirm=entry("Повторите пароль") if enroll else None
    choice=tk.IntVar(value=0)
    if enroll:
        for i,label in enumerate(("Мужской","Женский"),1):
            ttk.Radiobutton(form,text=label,variable=choice,value=i).pack(anchor="w")
    result=[]
    def submit(*_):
        pw=password.get()
        if enroll and (len(pw)<8 or pw!=confirm.get() or not choice.get()):
            messagebox.showerror(title,"Выберите пол и дважды введите пароль длиной от 8 символов",parent=root)
            return
        result.append((pw,choice.get()))
        root.destroy()
    ttk.Button(form,text="Создать персонажа" if enroll else "Войти",command=submit).pack(pady=(8,0))
    root.bind("<Return>",submit)
    password.focus_set()
    root.mainloop()
    if not result:
        raise ValueError("Вход отменён")
    return result[0]

