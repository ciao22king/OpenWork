package main

import "fmt"

func main() {
	a := 48
	b := 36
	steps := 0
	for guard := 1; guard <= 20; guard++ {
		if a > b {
			a = a - b
			steps += 1
		} else if b > a {
			b = b - a
			steps += 1
		}
	}
	fmt.Println(a)
	fmt.Println(steps)
}
