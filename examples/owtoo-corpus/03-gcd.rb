a = 48
b = 36
steps = 0
for guard in 1..20
  if a > b
    a = a - b
    steps += 1
  elsif b > a
    b = b - a
    steps += 1
  end
end
puts a
puts steps
