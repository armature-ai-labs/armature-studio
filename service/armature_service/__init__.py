"""Armature Studio local service: runs on the operator's computer, next to the hardware.

It drives the arms over USB serial and CAN (next builds), keeps the list of the user's devices, coordinates
STOP ALL across every device, and keeps one log for all of them. The microDuck runs its own Studio; this
service only remembers where it is and checks that it answers.
"""
VERSION = "0.2.0"
