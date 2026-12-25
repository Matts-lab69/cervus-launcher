#!/usr/bin/python3
import sys
import time

mode = sys.argv[-1].rsplit('/', 1)[-1]
config = sys.stdin.read()
if mode == 'secreto':
    assert 'clave-secreta' not in ' '.join(sys.argv)
    assert config == 'header = "Authorization: Bearer clave-secreta"\n'
    sys.stdout.write('bien200')
elif mode == 'grande':
    sys.stdout.write('x' * 10000)
elif mode == 'limitado':
    sys.stdout.write('429')
elif mode == 'redireccion':
    assert '--location' not in sys.argv
    sys.stdout.write('302')
elif mode == 'espera':
    sys.stdout.write('parcial')
    sys.stdout.flush()
    time.sleep(10)
else:
    raise ValueError('Modo de prueba desconocido')
