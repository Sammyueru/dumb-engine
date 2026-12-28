dumbcircuit 1
chip 1 surface.position 0,0
chip 2 time.elapsed 0,140
chip 3 math.add 220,60
chip 4 noise.clouds 440,60 scale=2.5
chip 5 math.smoothstep 660,60 max=0.6 min=0.45
chip 6 surface.rim 440,220 power=2
chip 7 math.max 880,120
chip 8 math.multiply 1100,120 b=0.1,0.6,1,1
chip 9 surface.output 1320,60
wire 1.local 3.a
wire 2.seconds 3.b
wire 3.out 4.point
wire 4.out 5.x
wire 5.out 7.a
wire 6.out 7.b
wire 7.out 8.a
wire 8.out 9.emissive
