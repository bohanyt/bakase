import { MoonIcon } from "@phosphor-icons/react";
import { useState } from "react";
import { currentTheme, setTheme, type Theme } from "./theme";
import "./theme-switch.css";

/** Baris "Mode gelap" di menu akun. Sakelarnya biasa: abu saat mati, gelap saat nyala.
 * Menu tetap terbuka supaya perubahannya langsung terlihat. */
export function ThemeMenuItem() {
  const [theme, setState] = useState<Theme>(currentTheme);
  const dark = theme === "dark";
  return (
    <button
      type="button"
      role="switch"
      aria-checked={dark}
      className="menu-switch"
      onClick={() => {
        const next: Theme = dark ? "light" : "dark";
        setTheme(next);
        setState(next);
      }}
    >
      <MoonIcon size={15} /> Mode gelap
      <span className="menu-switch-track" aria-hidden />
    </button>
  );
}

const PARTS = Array.from({ length: 11 }, (_, i) => i + 1);

/** Toggle geser kiri-kanan: matahari (terang) berubah jadi bulan (gelap). Dipakai di halaman masuk. */
export function ThemeToggle() {
  const [theme, setState] = useState<Theme>(currentTheme);
  return (
    <label className="theme-switch" title={theme === "dark" ? "Ganti ke mode terang" : "Ganti ke mode gelap"}>
      <input
        id="theme-switch"
        className="theme-switch__input"
        type="checkbox"
        role="switch"
        checked={theme === "dark"}
        onChange={(e) => {
          const next: Theme = e.target.checked ? "dark" : "light";
          setTheme(next);
          setState(next);
        }}
      />
      <span className="theme-switch__icon" aria-hidden>
        {PARTS.map((n) => (
          <span key={n} className={`theme-switch__part theme-switch__part--${n}`} />
        ))}
      </span>
      <span className="theme-switch__sr">Mode gelap</span>
    </label>
  );
}
