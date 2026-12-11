package main

import (
	"fmt"
	"os"

	"openwork.dev/openwork/translator"
)

func main() {
	if len(os.Args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: ow-translate <directory>")
		os.Exit(2)
	}
	wrapper, err := translator.Generate(os.Args[1])
	if err != nil {
		fmt.Fprintf(os.Stderr, "ow-translate: %v\n", err)
		os.Exit(1)
	}
	fmt.Print(wrapper)
}
