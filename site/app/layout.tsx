import type { Metadata, Viewport } from "next";
import { Geist, Geist_Mono } from "next/font/google";
import type { ReactNode } from "react";
import { Provider } from "@/components/provider";
import { asset } from "@/lib/site";
import "./global.css";

const sans = Geist({ subsets: ["latin"], variable: "--font-sans" });
const mono = Geist_Mono({ subsets: ["latin"], variable: "--font-mono" });

const title = "Granary · native playback for your self-hosted library";
const description =
  "Granary is a native Windows 11 client compatible with Silo media servers: libmpv and libplacebo playback, real HDR on OLED monitors, every display change restored.";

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

export const viewport: Viewport = { themeColor: "#000000", colorScheme: "dark" };

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="en" className={`${sans.variable} ${mono.variable} dark`} suppressHydrationWarning>
      <body className="flex min-h-screen flex-col font-sans antialiased">
        <Provider>{children}</Provider>
      </body>
    </html>
  );
}
