a = 48
b = 36
steps = 0
for guard in range(1, 21):
    if a > b:
        a = a - b
        steps += 1
    elif b > a:
        b = b - a
        steps += 1
print(a)
print(steps)
