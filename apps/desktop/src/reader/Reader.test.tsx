import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "../i18n";
import { type BookFormat, books } from "../lib/books";
import { catalog, type CatalogItemDetail } from "../lib/catalog";
import { Reader } from "./Reader";

vi.mock("pdfjs-dist", () => ({
  GlobalWorkerOptions: {},
  getDocument: () => ({
    promise: Promise.resolve({ numPages: 300, getPage: () => new Promise(() => undefined) }),
    destroy: () => Promise.resolve(),
  }),
}));

// For the whole file: effects still run while a test is taken down.
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const CHAPTER = (id: string) =>
  `<html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head><body><h1 id="${id}">${id}</h1></body></html>`;
const FILES: Record<string, string> = {
  "META-INF/container.xml": `<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>`,
  "c.opf": `<package xmlns="http://www.idpf.org/2007/opf"><manifest>
    <item id="nav" href="nav.xhtml" properties="nav" media-type="application/xhtml+xml"/>
    <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/>
    </manifest><spine><itemref idref="a"/><itemref idref="b"/></spine></package>`,
  "nav.xhtml": `<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol>
    <li><a href="a.xhtml">Start</a></li><li><a href="b.xhtml">Part two</a></li><li><a href="b.xhtml#deep">Deep</a></li></ol></nav></body></html>`,
  "a.xhtml": CHAPTER("first"),
  "b.xhtml": CHAPTER("deep"),
};

function open(format: BookFormat, entries: string[] = []) {
  vi.spyOn(books, "open").mockResolvedValue({ handle: "h", format, entries, size: 1 });
  vi.spyOn(catalog, "item").mockResolvedValue({
    content_id: "book",
    title: "A book",
    versions: [{ file_id: "f", container: format === "comic" ? "cbz" : format }],
  } as unknown as CatalogItemDetail);
  return render(
    <MemoryRouter initialEntries={["/servers/srv/read/book"]}>
      <Routes>
        <Route path="/servers/:serverId/read/:contentId" element={<Reader />} />
      </Routes>
    </MemoryRouter>,
  );
}

const save = vi.spyOn(books, "saveProgress");
const progress = vi.spyOn(books, "progress");

beforeEach(() => {
  localStorage.clear();
  save.mockResolvedValue(null);
  progress.mockResolvedValue(null);
  vi.spyOn(books, "close").mockResolvedValue(null);
  URL.createObjectURL = () => "blob:x";
  URL.revokeObjectURL = () => undefined;
});
afterEach(() => {
  vi.clearAllMocks();
});

const bytes = (s: string) => new TextEncoder().encode(s).buffer;

describe("Reader", () => {
  it("opens nothing and saves nothing when the saved position cannot be read", async () => {
    vi.spyOn(books, "entry").mockResolvedValue(bytes("%PDF"));
    progress.mockRejectedValue(Object.assign(new Error("down"), { code: "unreachable" }));
    const view = open("pdf");
    await screen.findByRole("alert");
    view.unmount();
    expect(save).not.toHaveBeenCalled();
  });

  it("opens a PDF that was never read at its first page", async () => {
    vi.spyOn(books, "entry").mockResolvedValue(bytes("%PDF"));
    open("pdf");
    await screen.findByText("Page 1 of 300");
  });

  it("goes to the place a contents entry points at, and stays there until the reader scrolls", async () => {
    vi.spyOn(books, "entry").mockImplementation((_, name) => Promise.resolve(bytes(FILES[name] ?? "")));
    const { container } = open("epub");
    await waitFor(() => {
      expect(container.querySelector("iframe")?.srcdoc).toContain("first");
    });
    fireEvent.click(screen.getByRole("button", { name: "Contents" }));
    fireEvent.click(screen.getByRole("button", { name: "Deep" }));
    await waitFor(() => {
      expect(container.querySelector("iframe")?.srcdoc).toContain("deep");
    });
    // jsdom lays nothing out and loads no `srcdoc`: give the frame a document with the target 700 px down.
    const frame = container.querySelector("iframe") as HTMLIFrameElement;
    const doc = document.implementation.createHTMLDocument("");
    doc.body.innerHTML = `<h1 id="deep">deep</h1>`;
    const target = doc.getElementById("deep") as HTMLElement;
    let top = 700;
    target.getBoundingClientRect = () => ({ top }) as DOMRect;
    let natural = 900;
    Object.defineProperty(doc.documentElement, "scrollHeight", {
      // As in a browser: never below the frame's own height.
      get: () => Math.max(natural, Number.parseFloat(frame.style.height)),
    });
    Object.defineProperty(frame, "contentDocument", { value: doc });
    const scroller = frame.parentElement as HTMLElement;
    fireEvent.load(frame);
    await waitFor(() => {
      expect(scroller.scrollTop).toBe(700);
    });
    expect(frame.style.height).toBe("900px");
    // A late image moves the target.
    top = 820;
    natural = 1400;
    fireEvent.load(frame);
    await waitFor(() => {
      expect(scroller.scrollTop).toBe(820);
    });
    expect(frame.style.height).toBe("1400px");
    // The content gets shorter: so does the frame.
    natural = 300;
    fireEvent.load(frame);
    await waitFor(() => {
      expect(frame.style.height).toBe("300px");
    });
    // The entry stays marked as the current one.
    fireEvent.click(screen.getByRole("button", { name: "Contents" }));
    expect(screen.getByRole("button", { name: "Deep" }).className).toContain("font-semibold");
  });

  it("shows a good comic page next to a damaged one", async () => {
    let good: (b: ArrayBuffer) => void = () => undefined;
    vi.spyOn(books, "entry").mockImplementation((_, name) =>
      name === "1.jpg" ? new Promise((r) => (good = r)) : Promise.reject(new Error("damaged")),
    );
    open("comic", ["1.jpg", "2.jpg"]);
    await screen.findAllByText("Page 1 of 2");
    await act(async () => {
      await Promise.resolve();
    });
    act(() => {
      good(bytes("jpg"));
    });
    await screen.findByRole("img");
  });
});
