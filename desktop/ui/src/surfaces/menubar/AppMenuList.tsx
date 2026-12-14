// One of the front app's menus, dropped from its name in the bar (WAI-ARIA
// menu pattern). Everything in it came from an app and is drawn as text
// nodes only: a label with markup in it shows the markup's characters, never
// the markup's effect.
//
// Keys: Up/Down move through the items (separators and disabled items are
// skipped; they wrap), Home/End jump, Enter or Space chooses, Left/Right go to
// the next menu in the bar, Escape or Tab close it.
import { useLayoutEffect, useRef } from "preact/hooks";
import type { MenuGroup } from "../../gen/MenuGroup";
import type { MenuItem } from "../../gen/MenuItem";

interface Props {
  id: string;
  group: MenuGroup;
  start: "first" | "last";
  /** The menu is on its way out (its exit is playing): no clicks, no focus. */
  leaving?: boolean;
  onChoose(item: MenuItem): void;
  /** Left (-1) or Right (+1): the neighbouring menu. */
  onSide(by: -1 | 1): void;
  onClose(key: "Escape" | "Tab"): void;
}

const usable = (i: MenuItem) => i.enabled && !i.separator;

export function AppMenuList({ id, group, start, leaving = false, onChoose, onSide, onClose }: Props) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const items = group.items;

  /** Focus the next usable item from `from`, going `by` steps at a time. */
  const move = (from: number, by: 1 | -1) => {
    const n = items.length;
    for (let k = 1; k <= n; k++) {
      const i = (((from + by * k) % n) + n) % n;
      const item = items[i];
      if (item && usable(item)) {
        refs.current[i]?.focus();
        return;
      }
    }
  };

  // Focus moves in as soon as it is drawn (a key pressed right after the
  // click already lands in the menu).
  useLayoutEffect(() => {
    if (start === "first") move(-1, 1);
    else move(items.length, -1);
  }, []);

  const onKeyDown = (e: KeyboardEvent) => {
    const at = refs.current.findIndex((r) => r === document.activeElement);
    switch (e.key) {
      case "ArrowDown":
        move(at, 1);
        break;
      case "ArrowUp":
        move(at < 0 ? items.length : at, -1);
        break;
      case "Home":
        move(-1, 1);
        break;
      case "End":
        move(items.length, -1);
        break;
      case "ArrowLeft":
        onSide(-1);
        break;
      case "ArrowRight":
        onSide(1);
        break;
      case "Escape":
      case "Tab":
        onClose(e.key);
        break;
      default:
        return;
    }
    e.preventDefault();
    e.stopPropagation();
  };

  return (
    <div class={leaving ? "menu app-menu leaving" : "menu app-menu"} inert={leaving} role="menu" id={id} aria-label={group.label} onKeyDown={onKeyDown}>
      {items.map((item, i) =>
        item.separator ? (
          <div key={item.id} class="menu-sep" role="separator" />
        ) : (
          <button
            key={item.id}
            type="button"
            role={item.checked === null ? "menuitem" : "menuitemcheckbox"}
            aria-checked={item.checked === null ? undefined : item.checked ? "true" : "false"}
            aria-disabled={item.enabled ? undefined : "true"}
            class="menu-item"
            data-item={item.id}
            tabIndex={-1}
            ref={(el) => {
              refs.current[i] = el;
            }}
            onClick={() => {
              if (item.enabled) onChoose(item);
            }}
          >
            <span class="menu-label" dir="auto">
              {item.checked ? `✓ ${item.label}` : item.label}
            </span>
            {item.shortcut !== null && <span class="menu-key">{item.shortcut}</span>}
          </button>
        ),
      )}
    </div>
  );
}
