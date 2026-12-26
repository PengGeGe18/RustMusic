export interface CtxItem {
  label?: string;
  id?: string;
  sep?: boolean;
  disabled?: boolean;
}

let ctxOpen = false;

export function hideContextMenu(): void {
  const menu = document.getElementById("ctxMenu");
  if (menu) {
    menu.classList.add("hidden");
    menu.innerHTML = "";
  }
  ctxOpen = false;
}

export function showContextMenu(
  items: CtxItem[],
  x: number,
  y: number,
  onPick: (id: string) => void,
): void {
  const menu = document.getElementById("ctxMenu");
  if (!menu) return;
  menu.innerHTML = "";
  for (const it of items) {
    if (it.sep) {
      const div = document.createElement("div");
      div.className = "ctx-sep";
      menu.appendChild(div);
      continue;
    }
    const div = document.createElement("div");
    div.className = "ctx-item" + (it.disabled ? " disabled" : "");
    div.textContent = it.label ?? "";
    if (!it.disabled && it.id) {
      div.addEventListener("click", () => {
        hideContextMenu();
        onPick(it.id!);
      });
    }
    menu.appendChild(div);
  }
  menu.classList.remove("hidden");
  const rect = menu.getBoundingClientRect();
  const left = Math.min(x, window.innerWidth - rect.width - 8);
  const top = Math.min(y, window.innerHeight - rect.height - 8);
  menu.style.left = `${Math.max(4, left)}px`;
  menu.style.top = `${Math.max(4, top)}px`;
  ctxOpen = true;
}

export function isContextMenuOpen(): boolean {
  return ctxOpen;
}

document.addEventListener("mousedown", (e) => {
  if (!ctxOpen) return;
  const menu = document.getElementById("ctxMenu");
  if (menu && !menu.contains(e.target as Node)) hideContextMenu();
});

export function confirmDialog(opts: {
  title: string;
  lines: string[];
  okText?: string;
  cancelText?: string;
  danger?: boolean;
}): Promise<boolean> {
  return new Promise((resolve) => {
    const host = document.getElementById("overlayHost");
    if (!host) {
      resolve(window.confirm(opts.lines.join("\n")));
      return;
    }
    const wrap = document.createElement("div");
    wrap.className = "modal-scrim";
    const card = document.createElement("div");
    card.className = "modal-card";
    const title = document.createElement("div");
    title.className = "modal-title";
    title.textContent = opts.title;
    card.appendChild(title);
    const body = document.createElement("div");
    body.className = "modal-body";
    for (const line of opts.lines) {
      const p = document.createElement("div");
      p.textContent = line;
      body.appendChild(p);
    }
    card.appendChild(body);
    const row = document.createElement("div");
    row.className = "modal-btns";
    const cancel = document.createElement("button");
    cancel.className = "btn dark";
    cancel.textContent = opts.cancelText ?? "取消";
    const ok = document.createElement("button");
    ok.className = "btn " + (opts.danger ? "danger" : "primary");
    ok.textContent = opts.okText ?? "确定";
    row.appendChild(cancel);
    row.appendChild(ok);
    card.appendChild(row);
    wrap.appendChild(card);
    host.appendChild(wrap);
    const close = (v: boolean) => {
      wrap.remove();
      document.removeEventListener("keydown", onKey, true);
      resolve(v);
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        ev.stopPropagation();
        close(false);
      }
    };
    document.addEventListener("keydown", onKey, true);
    cancel.addEventListener("click", () => close(false));
    ok.addEventListener("click", () => close(true));
    wrap.addEventListener("click", (ev) => {
      if (ev.target === wrap) close(false);
    });
  });
}

export function isModalOpen(): boolean {
  const host = document.getElementById("overlayHost");
  return !!host && host.querySelector(".modal-scrim") !== null;
}
