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

const title = "nuaro, a Windows player for your Silo library";
const description =
  "Watch your Silo library in 4K HDR at your desk or on the TV, with a mouse, keyboard or Xbox controller. A free, open-source Windows 11 app built with Rust and libmpv.";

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
  themeColor: "#141417",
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
