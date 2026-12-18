import type { Metadata, Viewport } from "next";
import localFont from "next/font/local";
import type { ReactNode } from "react";
import { Provider } from "@/components/provider";
import { asset } from "@/lib/site";
import "./global.css";

const sans = localFont({
  src: "./jakarta.ttf",
  variable: "--jakarta",
  weight: "200 800",
  display: "swap",
});

const title = "Granary · Native Silo player for Windows 11";
const description =
  "Browse your Silo library, watch 4K HDR films, listen to audiobooks and read books in a free, open-source Windows 11 app built with Rust, Slint and libmpv.";

export const metadata: Metadata = {
  metadataBase: new URL("https://mrghxst.github.io"),
  title,
  description,
  openGraph: {
    title,
    description,
    type: "website",
    images: [{ url: asset("/og.jpg"), width: 1200, height: 630 }],
  },
  twitter: { card: "summary_large_image" },
  icons: { icon: asset("/icon.svg") },
};

export const viewport: Viewport = {
  themeColor: "#0d0d10",
  colorScheme: "dark",
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html
      lang="en"
      className={`${sans.variable} dark`}
      suppressHydrationWarning
    >
      <body className="flex min-h-screen flex-col font-sans antialiased">
        <Provider>{children}</Provider>
      </body>
    </html>
  );
}
