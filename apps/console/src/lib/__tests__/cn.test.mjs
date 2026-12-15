import assert from 'node:assert/strict'
import test from 'node:test'
import { cn, joinClass } from '../cn.ts'

test('cn filters falsy values and joins truthy class names', () => {
  assert.equal(cn('px-3', false, null, undefined, '', 'py-2', 'text-xs'), 'px-3 py-2 text-xs')
  assert.equal(cn(false, null, undefined), '')
  assert.equal(cn('only-one'), 'only-one')
})

test('joinClass is an alias of cn', () => {
  assert.equal(joinClass, cn)
  assert.equal(joinClass('a', undefined, 'b'), 'a b')
})
