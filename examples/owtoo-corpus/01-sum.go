package main

import "fmt"

func add(a int, b int) int {
	return a + b
}

func main() {
	total := 0
	for i := 1; i < 6; i++ {
		total += i
	}
	step := 10
	for k := 1; k < 4; k++ {
		total += step
		step += 10
	}
	i := 0
	for j := 1; j < 4; j++ {
		i += 1
	}
	if total > 10 {
		fmt.Println("big")
		fmt.Println(total)
	} else {
		fmt.Println("small")
	}
	fmt.Println(add(total, i))
}
