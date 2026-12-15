import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { FeedbackPanel } from "./AdminFeedback";

const item = {
  reason: null, comment: null, question: null, answer: null, created_at: 1765700000,
  user_email: "uji@contoh.test", user_department: "Review", conversation_id: null, conversation_title: null, message_id: null,
};
const list = {
  up: 3,
  down: 1,
  items: [
    { ...item, id: 1, rating: "down" as const, reason: "salah", user_name: "Pengguna Kurang", user_role: "user" as const },
    { ...item, id: 2, rating: "up" as const, user_name: "Pengguna Bagus", user_role: "admin" as const },
  ],
};

describe("Feedback admin", () => {
  it("meringkas dalam satu baris dan menyaring Semua, Kurang, Bagus", () => {
    const semua = renderToStaticMarkup(<FeedbackPanel list={list} filter="all" onFilter={vi.fn()} onOpenChat={vi.fn()} />);
    expect(semua).toContain("<strong>75% puas</strong> · 3 bagus · 1 kurang");
    expect(semua).toContain('aria-pressed="true">Semua</button>');
    expect(semua).toContain('aria-pressed="false">Kurang</button>');
    expect(semua).toContain('aria-pressed="false">Bagus</button>');
    expect(semua).toContain("Pengguna Kurang");
    expect(semua).toContain("Pengguna Bagus");
    expect(semua).toContain(">Admin</span>");
    expect(semua).not.toContain(">User</span>");

    const kurang = renderToStaticMarkup(<FeedbackPanel list={list} filter="down" onFilter={vi.fn()} onOpenChat={vi.fn()} />);
    expect(kurang).toContain('aria-pressed="true">Kurang</button>');
    expect(kurang).toContain("Pengguna Kurang");
    expect(kurang).not.toContain("Pengguna Bagus");

    const bagus = renderToStaticMarkup(<FeedbackPanel list={{ ...list, items: [list.items[0]] }} filter="up" onFilter={vi.fn()} onOpenChat={vi.fn()} />);
    expect(bagus).toContain("Belum ada feedback bagus.");
    expect(bagus).not.toContain("Pengguna Kurang");
  });
});
