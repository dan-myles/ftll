import type { ThemeProviderProps as NextThemeProviderProps } from "next-themes"

import { ThemeProvider as NextThemeProvider } from "next-themes"

function ThemeProvider(props: NextThemeProviderProps) {
  return (
    <NextThemeProvider
      attribute="class"
      defaultTheme="system"
      disableTransitionOnChange
      enableColorScheme
      enableSystem
      {...props}
    />
  )
}

export { ThemeProvider }
